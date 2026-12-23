//! Prints the Claude Code setting Work Time offers for a program, for the packaged-exe check.
fn main() {
    let program = std::env::args_os().nth(1).expect("the program's path");
    println!(
        "{{{}}}",
        work_time_quota::capture::setting(program.as_ref(), cfg!(windows))
    );
}
