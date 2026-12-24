//! Asks the app's own check about one setup, for `e2e/windows-update.ps1`:
//! `verify-setup <setup> <version> <owner key> <subject> [identity]` prints `accepted` or why not.

use work_time_update::owner;
use work_time_update::trust::{Authenticode, Publisher, Trust};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let trust = Authenticode {
        publishers: vec![Publisher {
            subject: args[3].clone(),
            identity: args.get(4).cloned(),
        }],
        owner: vec![owner::key(&args[2]).expect("a minisign Ed25519 public key")],
    };
    let version = args[1].parse().expect("a version");
    match trust.check(args[0].as_ref(), &version) {
        Ok(_) => println!("accepted"),
        Err(why) => println!("{why:?}"),
    }
}
