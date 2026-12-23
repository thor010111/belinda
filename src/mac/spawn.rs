//! Runs the user's commands without lending them Belinda's permissions.
//!
//! macOS asks who is responsible for a process when it checks a permission, and that is normally whoever started it. Any
//! program could then have Belinda run a command that controls other applications or reads the keyboard.

use std::ffi::{CString, c_int, c_short};
use std::io::Error;
use std::ptr::null_mut;

unsafe extern "C" {
    /// Private, but what terminals and browsers use for the same purpose. Makes the child responsible for itself.
    fn responsibility_spawnattrs_setdisclaim(attributes: *mut libc::posix_spawnattr_t, disclaim: c_int) -> c_int;
    fn _NSGetEnviron() -> *mut *mut *mut libc::c_char;
}

fn check(code: c_int) -> Result<(), Error> {
    if code == 0 { Ok(()) } else { Err(Error::from_raw_os_error(code)) }
}

/// Starts a shell command and returns its process ID. The caller has to wait for it.
pub fn shell(command: &str) -> Result<libc::pid_t, Error> {
    let command = CString::new(command)?;
    let arguments =
        [c"/bin/sh".as_ptr().cast_mut(), c"-c".as_ptr().cast_mut(), command.as_ptr().cast_mut(), null_mut()];
    // Start with ordinary signals, as Belinda blocks some, and with no open files but the standard ones.
    let flags = libc::POSIX_SPAWN_SETSIGMASK | libc::POSIX_SPAWN_SETSIGDEF | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
    let mut pid = 0;
    // SAFETY: attributes and actions are initialized before use and destroyed once. All strings outlive the call.
    unsafe {
        let (mut attributes, mut files) = (null_mut(), null_mut());
        check(libc::posix_spawnattr_init(&mut attributes))?;
        if let Err(e) = check(libc::posix_spawn_file_actions_init(&mut files)) {
            libc::posix_spawnattr_destroy(&mut attributes);
            return Err(e);
        }
        let mut signals: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        let mut defaults = signals;
        libc::sigaddset(&mut defaults, libc::SIGPIPE);
        let result = check(responsibility_spawnattrs_setdisclaim(&mut attributes, 1))
            .and_then(|()| check(libc::posix_spawnattr_setflags(&mut attributes, flags as c_short)))
            .and_then(|()| check(libc::posix_spawnattr_setsigmask(&mut attributes, &signals)))
            .and_then(|()| check(libc::posix_spawnattr_setsigdefault(&mut attributes, &defaults)))
            .and_then(|()| {
                let null = c"/dev/null".as_ptr();
                check(libc::posix_spawn_file_actions_addopen(&mut files, 0, null, libc::O_RDONLY, 0))
            })
            .and_then(|()| check(libc::posix_spawn_file_actions_adddup2(&mut files, 1, 1)))
            .and_then(|()| check(libc::posix_spawn_file_actions_adddup2(&mut files, 2, 2)))
            .and_then(|()| {
                let environment = *_NSGetEnviron();
                check(libc::posix_spawn(&mut pid, arguments[0], &files, &attributes, arguments.as_ptr(), environment))
            });
        libc::posix_spawn_file_actions_destroy(&mut files);
        libc::posix_spawnattr_destroy(&mut attributes);
        result.map(|()| pid)
    }
}

/// Waits for a command to finish and returns its status.
pub fn wait(pid: libc::pid_t) -> c_int {
    let mut status = 0;
    // SAFETY: `status` is a valid place for the result.
    while unsafe { libc::waitpid(pid, &mut status, 0) } == -1
        && Error::last_os_error().raw_os_error() == Some(libc::EINTR)
    {}
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" {
        fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
    }

    fn responsible(pid: libc::pid_t) -> libc::pid_t {
        // SAFETY: takes and returns plain numbers.
        unsafe { responsibility_get_pid_responsible_for_pid(pid) }
    }

    #[test]
    fn commands_answer_for_themselves() {
        let mut inherited = std::process::Command::new("/bin/sleep").arg("5").spawn().unwrap();
        let own = shell("exec /bin/sleep 5").unwrap();
        let (theirs, ours) = (responsible(inherited.id() as i32), responsible(own));
        inherited.kill().unwrap();
        inherited.wait().unwrap();
        // SAFETY: our own child, not waited for yet.
        unsafe { libc::kill(own, libc::SIGTERM) };
        assert_eq!(wait(own), libc::SIGTERM);
        assert_ne!(theirs, inherited.id() as i32, "without the change, the parent's side is responsible");
        assert_eq!(ours, own);
    }

    #[test]
    fn runs_commands() {
        assert_eq!(libc::WEXITSTATUS(wait(shell("read x; test -n \"$HOME\" && exit 7").unwrap())), 7);
        assert!(shell("a\0b").is_err());
    }
}
