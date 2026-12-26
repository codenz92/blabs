//! Works out who is running this, so there is something to look for. Nothing leaves the computer.

use blabs::Me;
use std::{env, process::Command};

pub fn look_up(user: Option<String>) -> Me {
    let username = user.or_else(|| env::var("USER").or_else(|_| env::var("USERNAME")).ok());
    let account = username.clone().unwrap_or_default();

    let mut names = run("id", &["-F"]); // macOS only, fails quietly elsewhere
    #[cfg(unix)]
    names.extend(name_from_passwd(&account));
    #[cfg(windows)]
    names.extend(windows::names(&account));
    // A git name is often a handle people publish on purpose, so only take ones that look like a full name.
    names.extend(run("git", &["config", "--get-all", "user.name"]).into_iter().filter(|n| n.contains(' ')));

    let mut computers = run("hostname", &[]);
    if cfg!(target_os = "macos") {
        computers.extend(run("scutil", &["--get", "ComputerName"]));
        computers.extend(run("scutil", &["--get", "LocalHostName"]));
    }

    let emails = run("git", &["config", "--get-all", "user.email"]);
    Me::new(username, names, computers, emails)
}

#[cfg(unix)]
fn name_from_passwd(account: &str) -> Option<String> {
    let file = std::fs::read_to_string("/etc/passwd").ok()?;
    let line = file.lines().find(|l| l.split(':').next() == Some(account))?;
    Some(line.split(':').nth(4)?.split(',').next()?.to_string())
}

fn run(program: &str, args: &[&str]) -> Vec<String> {
    let Ok(out) = Command::new(program).args(args).output() else { return Vec::new() };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().to_string()).collect()
}

/// Windows keeps the full name in one of two places, depending on who manages the account.
#[cfg(windows)]
mod windows {
    use std::{ffi::c_void, ptr};

    const NAME_DISPLAY: i32 = 3;

    /// USER_INFO_10, the most that can be read without being an administrator.
    #[repr(C)]
    struct UserInfo {
        name: *const u16,
        comment: *const u16,
        user_comment: *const u16,
        full_name: *const u16,
    }

    #[link(name = "secur32", kind = "raw-dylib")]
    extern "system" {
        fn GetUserNameExW(format: i32, name: *mut u16, size: *mut u32) -> u8;
    }

    #[link(name = "netapi32", kind = "raw-dylib")]
    extern "system" {
        fn NetUserGetInfo(server: *const u16, user: *const u16, level: u32, info: *mut *mut UserInfo) -> u32;
        fn NetApiBufferFree(buffer: *mut c_void) -> u32;
    }

    pub fn names(account: &str) -> Vec<String> {
        [work_account(), home_account(account)].into_iter().flatten().collect()
    }

    /// Accounts run by a company or school.
    fn work_account() -> Option<String> {
        let mut name = [0u16; 512];
        let mut size = name.len() as u32;
        // SAFETY: `size` is the length of `name`, and Windows writes no more than that.
        let ok = unsafe { GetUserNameExW(NAME_DISPLAY, name.as_mut_ptr(), &mut size) };
        (ok != 0).then(|| String::from_utf16_lossy(name.split(|&c| c == 0).next().unwrap_or_default()))
    }

    /// Accounts that only exist on this computer, and Microsoft accounts.
    fn home_account(account: &str) -> Option<String> {
        let account: Vec<u16> = account.encode_utf16().chain([0]).collect();
        let mut info: *mut UserInfo = ptr::null_mut();
        // SAFETY: `account` ends in a zero. On success `info` points to a USER_INFO_10 whose strings end in
        // a zero too. Everything is copied out before the memory is handed back.
        unsafe {
            if NetUserGetInfo(ptr::null(), account.as_ptr(), 10, &mut info) != 0 || info.is_null() {
                return None;
            }
            let name = text((*info).full_name);
            NetApiBufferFree(info.cast());
            name
        }
    }

    /// SAFETY: `start` must be null or point to text that ends in a zero.
    unsafe fn text(start: *const u16) -> Option<String> {
        if start.is_null() {
            return None;
        }
        let len = (0..).take_while(|&i| *start.add(i) != 0).count();
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(start, len)))
    }
}
