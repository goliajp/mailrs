//! Set up the first administrator of a PostgreSQL installation from its host.
#[cfg(not(feature = "spg"))]
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [address] = args.as_slice() else {
        eprintln!("Usage: mailrs-bootstrap-admin MAILBOX_ADDRESS");
        return std::process::ExitCode::from(2);
    };
    match mailrs_server::bootstrap_admin::grant(address).await {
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

#[cfg(feature = "spg")]
fn main() -> std::process::ExitCode {
    eprintln!("This command requires the PostgreSQL core.");
    std::process::ExitCode::FAILURE
}
