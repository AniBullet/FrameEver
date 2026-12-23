use std::process::{Child, Command};

pub fn spawn(command: &mut Command) -> std::io::Result<Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        keep_standard_handles_out_of_children();
    }
    command.spawn()
}

#[cfg(windows)]
fn keep_standard_handles_out_of_children() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{
        HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
    };

    for handle in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        if handle.is_null() {
            continue;
        }
        if let Err(error) =
            unsafe { SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) }
        {
            tracing::debug!("could not keep a standard handle out of child processes: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };

    const ROLE: &str = "FRAMEEVER_DETACHED_TEST_ROLE";
    const SLEEP: Duration = Duration::from_secs(12);

    fn this_test() -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args([
            "--exact",
            "detached::tests::a_detached_child_does_not_hold_the_callers_pipes_open",
            "--nocapture",
        ]);
        command
    }

    #[test]
    fn a_detached_child_does_not_hold_the_callers_pipes_open() {
        match std::env::var(ROLE).as_deref() {
            Ok("child") => std::thread::sleep(SLEEP),
            Ok("parent") => {
                spawn(
                    this_test()
                        .env(ROLE, "child")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null()),
                )
                .unwrap();
            }
            _ => {
                let started = Instant::now();
                let output = this_test().env(ROLE, "parent").output().unwrap();
                assert!(output.status.success());
                assert!(
                    started.elapsed() < SLEEP / 2,
                    "the caller waited {:?} for a detached child",
                    started.elapsed()
                );
            }
        }
    }
}
