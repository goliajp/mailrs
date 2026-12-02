//! Set up the first Mailrs administrator from the Docker host.

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [command, username] = args.as_slice()
        && command == "init"
    {
        return mailrs_core_sidestate::installation::host_init(username);
    }
    if let [command, username] = args.as_slice()
        && command == "enroll"
    {
        return mailrs_core_sidestate::installation::host_enroll(username);
    }
    let [address] = args.as_slice() else {
        eprintln!(
            "Usage: mailrs-bootstrap-admin init USERNAME | enroll USERNAME | mailrs-bootstrap-admin MAILBOX_ADDRESS"
        );
        return std::process::ExitCode::from(2);
    };
    match mailrs_fastcore::boot::bootstrap_admin(address) {
        Ok(()) => {
            println!("{address} is the installation administrator.");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Administrator setup failed: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
