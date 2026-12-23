//! Asks the app's own check about one setup, for `e2e/windows-update.ps1`:
//! `verify-setup <setup> <version> <subject> [identity]` prints `accepted` or why not.

use work_time_update::trust::{Authenticode, Publisher, Trust};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let trust = Authenticode {
        publishers: vec![Publisher {
            subject: args[2].clone(),
            identity: args.get(3).cloned(),
        }],
    };
    let version = args[1].parse().expect("a version");
    match trust.check(args[0].as_ref(), &version) {
        Ok(_) => println!("accepted"),
        Err(why) => println!("{why:?}"),
    }
}
