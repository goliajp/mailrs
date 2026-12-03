//! Set up the first Mailrs administrator from the Docker host.

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [command, username, id] = args.as_slice()
        && command == "retire-instance-admin"
    {
        return mailrs_core_sidestate::installation::administrators::host_retire(username, id);
    }
    if let [command, username] = args.as_slice()
        && command == "add-instance-admin"
    {
        return mailrs_core_sidestate::installation::administrators::host_create(username);
    }
    if args.as_slice() == ["inventory-agent-keys"] {
        return mailrs_core_sidestate::installation::key_inventory::host_inventory();
    }
    if let [command, username] = args.as_slice()
        && command == "revoke-sessions"
    {
        return mailrs_core_sidestate::installation::login::host_revoke_sessions(username);
    }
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
    if let [command, username] = args.as_slice()
        && command == "recover"
    {
        return mailrs_core_sidestate::installation::host_recover(username);
    }
    let [address] = args.as_slice() else {
        eprintln!(
            "Usage: mailrs-bootstrap-admin inventory-agent-keys | add-instance-admin USERNAME | retire-instance-admin USERNAME ID | revoke-sessions USERNAME | init USERNAME | enroll USERNAME | recover USERNAME | mailrs-bootstrap-admin MAILBOX_ADDRESS"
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
