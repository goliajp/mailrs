//! Set up the first administrator of a PostgreSQL installation from its host.
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let Some(result) = mailrs_core_sidestate::installation::host_command(&args) {
        return result;
    }
    let [address] = args.as_slice() else {
        eprintln!("{}", mailrs_core_sidestate::installation::HOST_USAGE);
        return std::process::ExitCode::from(2);
    };
    legacy_grant(address).await
}

#[cfg(not(feature = "spg"))]
async fn legacy_grant(address: &str) -> std::process::ExitCode {
    match mailrs_server::bootstrap_admin::grant(address).await {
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

#[cfg(feature = "spg")]
async fn legacy_grant(_address: &str) -> std::process::ExitCode {
    eprintln!("This command requires the PostgreSQL core.");
    std::process::ExitCode::FAILURE
}
