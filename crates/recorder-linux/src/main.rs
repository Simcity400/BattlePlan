#[cfg(target_os = "linux")]
mod native;
#[cfg(target_os = "linux")]
mod worker;

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    worker::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("The native Linux recorder requires Linux.");
    std::process::ExitCode::FAILURE
}
