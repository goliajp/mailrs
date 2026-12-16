//! Dry run of the management passkey record conversion. Reads a file with
//! one stored factor document per line, converts every passkey, encodes the
//! document again and reads it back. Prints only `ok` or `FAIL <reason>`
//! with the first 8 hex digits of sha256(credential id), and totals.
//!
//! cargo run -p mailrs-webapi --example passkey_rehearsal -- <file>
//! cargo run -p mailrs-webapi --example passkey_rehearsal -- --kevy <url>
//!
//! With `--kevy` it reads every administrator's factor from that kevy
//! instead of a file, so no copy of the documents is written anywhere.
use std::io::BufRead;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!(
            "usage: passkey_rehearsal <file with one factor document per line> | --kevy <url>"
        );
        return ExitCode::from(2);
    };
    let documents: Vec<Vec<u8>> = if path == "--kevy" {
        let Some(url) = std::env::args().nth(2) else {
            eprintln!("--kevy needs a url");
            return ExitCode::from(2);
        };
        match from_kevy(&url) {
            Ok(documents) => documents,
            Err(stage) => {
                eprintln!("cannot read factors from kevy: {stage}");
                return ExitCode::from(2);
            }
        }
    } else {
        match from_file(&path) {
            Ok(documents) => documents,
            Err(code) => return code,
        }
    };
    tally(&documents)
}

fn from_kevy(url: &str) -> Result<Vec<Vec<u8>>, &'static str> {
    use mailrs_core_sidestate::installation::{administrators, login};
    let mut db = kevy_client::Connection::connect(url).map_err(|_| "connect")?;
    let admins = administrators::list(&mut db).map_err(|_| "list administrators")?;
    let mut documents = Vec::new();
    let mut without_factor = 0usize;
    for admin in &admins {
        match login::registered(&mut db, &admin.username) {
            Ok((_, factor)) => documents.push(factor),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => without_factor += 1,
            Err(_) => return Err("read factor"),
        }
    }
    println!(
        "administrators {} with factor {} without factor {without_factor}",
        admins.len(),
        documents.len()
    );
    Ok(documents)
}

fn from_file(path: &std::ffi::OsStr) -> Result<Vec<Vec<u8>>, ExitCode> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("cannot open {}: {e}", path.to_string_lossy());
            return Err(ExitCode::from(2));
        }
    };
    let mut documents = Vec::new();
    for (n, line) in std::io::BufReader::new(file).split(b'\n').enumerate() {
        match line {
            Ok(line) if line.iter().all(u8::is_ascii_whitespace) => {}
            Ok(line) => documents.push(line),
            Err(e) => {
                eprintln!("read error after line {n}: {}", e.kind());
                return Err(ExitCode::from(2));
            }
        }
    }
    Ok(documents)
}

fn tally(lines: &[Vec<u8>]) -> ExitCode {
    let (mut ok, mut failed, mut documents, mut unreadable) = (0usize, 0usize, 0usize, 0usize);
    for (n, line) in lines.iter().enumerate() {
        documents += 1;
        match mailrs_webapi::handlers::rehearse_passkeys(line) {
            Err(reason) => {
                unreadable += 1;
                println!("FAIL document {} {reason}", n + 1);
            }
            Ok(checks) => {
                for check in checks {
                    let fingerprint = check.fingerprint.as_deref().unwrap_or("????????");
                    match check.outcome {
                        Ok(()) => {
                            ok += 1;
                            println!("ok {fingerprint}");
                        }
                        Err(reason) => {
                            failed += 1;
                            println!("FAIL {fingerprint} {reason}");
                        }
                    }
                }
            }
        }
    }
    println!("documents {documents} unreadable {unreadable} keys ok {ok} keys failed {failed}");
    if failed == 0 && unreadable == 0 && documents > 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
