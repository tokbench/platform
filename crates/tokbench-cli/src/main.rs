mod cli;
mod commands;
mod error;
mod hardware;
mod kernel;
mod release;
mod toolchain;

fn main() {
    if let Err(err) = cli::dispatch() {
        eprintln!("ERROR: {err}");
        std::process::exit(1);
    }
}
