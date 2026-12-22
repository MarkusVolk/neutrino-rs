use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::Command;

/// Lets the program have these files under the numbers they have here, and none but these. Short of memory the kernel
/// is to end it before anything else.
pub fn hand_to(command: &mut Command, files: Vec<OwnedFd>) {
    let prepare = move || {
        // SAFETY: only system calls, as between fork and exec there is nothing else to use
        unsafe {
            // closed by exec, as the pipe that tells of a failed start is one of them
            libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, libc::CLOSE_RANGE_CLOEXEC);
            for file in &files {
                if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            let score = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if score >= 0 {
                libc::write(score, c"1000".as_ptr().cast(), 4);
                libc::close(score);
            }
        }
        Ok(())
    };
    // SAFETY: as above; the files live as long as the command
    unsafe { command.pre_exec(prepare) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    #[test]
    fn only_the_files_that_were_given() {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let (_kept, other) = UnixStream::pair().unwrap();
        // as a library may leave it
        unsafe { libc::fcntl(other.as_raw_fd(), libc::F_SETFD, 0) };
        let (given, hidden) = (theirs.as_raw_fd(), other.as_raw_fd());
        let mut command = Command::new("/bin/sh");
        let script =
            format!("read word <&{given}; cat /proc/self/oom_score_adj; test -e /proc/self/fd/{hidden} || echo $word");
        command.args(["-c", &script]).stdout(std::process::Stdio::piped());
        hand_to(&mut command, vec![theirs.into()]);
        let mut child = command.spawn().unwrap();
        ours.write_all(b"hello\n").unwrap();
        let mut said = String::new();
        child.stdout.take().unwrap().read_to_string(&mut said).unwrap();
        assert_eq!(said, "1000\nhello\n");
        child.wait().unwrap();
    }
}
