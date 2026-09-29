use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "nagatha-ctl")]
#[command(about = "Send commands to the running Nagatha instance")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Task {
        name: String,
        #[arg(short, long)]
        est_mins: Option<u32>,
    },
    Done,
    Remind {
        at: String,
        text: String,
    },
    Did {
        what: String,
    },
    Pause {
        secs: Option<u64>,
    },
    Resume,
    MercyOn,
    MercyOff,
    Status,
    Purge,
    Report {
        day: bool,
    },
}

fn main() {
    let cli = Cli::parse();
    let _ = cli;
    eprintln!("nagatha-ctl: not yet implemented (Phase 3+)");
}
