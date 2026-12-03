//! Set up the first Mailrs administrator from the Docker host.

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let Some(result) = mailrs_core_sidestate::installation::host_command(&args) {
        return result;
    }
    let [address] = args.as_slice() else {
        eprintln!(
            "Usage: mailrs-bootstrap-admin installation-status | kit-status | kit-activate | kit-redeem | after-restore | inventory-agent-keys | inventory-web-overrides | review-legacy-aliases | add-instance-admin USERNAME | retire-instance-admin USERNAME ID | revoke-sessions USERNAME | init USERNAME | enroll USERNAME | recover USERNAME | mailrs-bootstrap-admin MAILBOX_ADDRESS"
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
