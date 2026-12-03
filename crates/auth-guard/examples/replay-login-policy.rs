//! Read pseudonymized LoginEvent JSONL, oldest first, from standard input.
use mailrs_auth_guard::login::{LoginPolicy, replay};
use std::io::{self, BufRead};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let start = args
        .next()
        .ok_or("expected measurement start as Unix seconds")?
        .parse()?;
    if args.next().is_some() {
        return Err("expected one argument".into());
    }
    let events = io::stdin().lock().lines().enumerate().map(|(i, line)| {
        serde_json::from_str(&line?).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid event on line {}", i + 1),
            )
        })
    });
    println!(
        "{}",
        replay::summarize(events, &LoginPolicy::default(), start)?
    );
    Ok(())
}
