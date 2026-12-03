//! Set up the first Mailrs administrator from the Docker host.

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let Some(result) = mailrs_core_sidestate::installation::host_command(&args) {
        return result;
    }
    let [address] = args.as_slice() else {
        eprintln!("{}", mailrs_core_sidestate::installation::HOST_USAGE);
        return std::process::ExitCode::from(2);
    };
    match mailrs_fastcore::boot::bootstrap_admin(address) {
        Ok(()) => {
            println!("{address} has legacy mailbox super permissions.");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Administrator setup failed: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
