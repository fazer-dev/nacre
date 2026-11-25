//! Check a user's password with PAM, like a login screen does. Used by the lock screen.
//!
//! The password is only ever handed to PAM (through its conversation callback) and is not stored or logged here.
//! PAM service: `GLASS_PAM_SERVICE`, else "login" (so the system's normal login rules apply).
use std::ffi::{CStr, CString, c_char, c_int, c_void};

#[derive(Debug, Clone, PartialEq)]
pub enum AuthError {
    /// Wrong password (or the account may not log in).
    Denied,
    /// PAM itself failed to start or answer: not a statement about the password.
    Unavailable(String),
}

/// Something that can check a password. The lock screen holds one; tests use a fake.
pub trait Authenticator: Send + Sync {
    fn check(&self, user: &str, password: &str) -> Result<(), AuthError>;
}

pub struct Pam;
impl Authenticator for Pam {
    fn check(&self, user: &str, password: &str) -> Result<(), AuthError> {
        authenticate(&service(), user, password)
    }
}
/// Accepts exactly one password. For tests and demos only: nothing in Glass uses it by default.
pub struct FixedPassword(pub String);
impl Authenticator for FixedPassword {
    fn check(&self, _user: &str, password: &str) -> Result<(), AuthError> {
        if password == self.0 { Ok(()) } else { Err(AuthError::Denied) }
    }
}
pub fn service() -> String {
    std::env::var("GLASS_PAM_SERVICE").unwrap_or_else(|_| "login".into())
}

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}
#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}
type ConvFn = extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int;
#[repr(C)]
struct PamConv {
    conv: ConvFn,
    appdata_ptr: *mut c_void,
}
enum PamHandle {}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const PamConv, handle: *mut *mut PamHandle) -> c_int;
    fn pam_authenticate(handle: *mut PamHandle, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: *mut PamHandle, flags: c_int) -> c_int;
    fn pam_end(handle: *mut PamHandle, status: c_int) -> c_int;
}
unsafe extern "C" {
    fn calloc(n: usize, size: usize) -> *mut c_void;
    fn strdup(s: *const c_char) -> *mut c_char;
    fn free(p: *mut c_void);
}

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_CONV_ERR: c_int = 19;
const PAM_AUTH_ERR: c_int = 7;
const PAM_USER_UNKNOWN: c_int = 10;
const PAM_MAXTRIES: c_int = 8;
const PAM_PERM_DENIED: c_int = 6;
const PAM_ACCT_EXPIRED: c_int = 13;
const PAM_NEW_AUTHTOK_REQD: c_int = 12;

/// The conversation: every password prompt is answered with the password; informational messages are ignored.
extern "C" fn converse(n: c_int, msgs: *mut *const PamMessage, out: *mut *mut PamResponse, data: *mut c_void) -> c_int {
    unsafe {
        if n <= 0 || msgs.is_null() || out.is_null() {
            return PAM_CONV_ERR;
        }
        let password = data as *const c_char;
        let resp = calloc(n as usize, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
        if resp.is_null() {
            return PAM_CONV_ERR;
        }
        for i in 0..n as isize {
            let m = *msgs.offset(i);
            if matches!((*m).msg_style, PAM_PROMPT_ECHO_OFF | PAM_PROMPT_ECHO_ON) {
                let dup = strdup(password);
                if dup.is_null() {
                    for j in 0..i {
                        free((*resp.offset(j)).resp as *mut c_void);
                    }
                    free(resp as *mut c_void);
                    return PAM_CONV_ERR;
                }
                (*resp.offset(i)).resp = dup;
            }
        }
        *out = resp;
        PAM_SUCCESS
    }
}

/// Run the PAM auth + account stacks for `user`. Blocks (a failed login may be delayed by PAM): call from a thread.
pub fn authenticate(service: &str, user: &str, password: &str) -> Result<(), AuthError> {
    let (Ok(svc), Ok(usr), Ok(pw)) = (CString::new(service), CString::new(user), CString::new(password)) else {
        return Err(AuthError::Denied); // an embedded NUL can never be a valid password
    };
    unsafe {
        let conv = PamConv { conv: converse, appdata_ptr: pw.as_ptr() as *mut c_void };
        let mut h: *mut PamHandle = std::ptr::null_mut();
        let rc = pam_start(svc.as_ptr(), usr.as_ptr(), &conv, &mut h);
        if rc != PAM_SUCCESS || h.is_null() {
            return Err(AuthError::Unavailable(format!("pam_start failed ({rc})")));
        }
        let mut rc = pam_authenticate(h, 0);
        if rc == PAM_SUCCESS {
            rc = pam_acct_mgmt(h, 0);
            // an expired password still proves who you are; the lock screen is not the place to change it
            if rc == PAM_NEW_AUTHTOK_REQD {
                rc = PAM_SUCCESS;
            }
        }
        pam_end(h, rc);
        match rc {
            PAM_SUCCESS => Ok(()),
            PAM_AUTH_ERR | PAM_USER_UNKNOWN | PAM_MAXTRIES | PAM_PERM_DENIED | PAM_ACCT_EXPIRED => Err(AuthError::Denied),
            other => Err(AuthError::Unavailable(format!("PAM answered {other} ({})", describe(other)))),
        }
    }
}
fn describe(rc: c_int) -> &'static str {
    match rc {
        4 => "service error",
        5 => "system error",
        9 => "credentials unavailable",
        _ => "unexpected",
    }
}
#[allow(dead_code)]
fn _unused(_: &CStr) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake for the code that sits on top.
    pub struct Fake(pub &'static str);
    impl Authenticator for Fake {
        fn check(&self, _: &str, p: &str) -> Result<(), AuthError> {
            if p == self.0 { Ok(()) } else { Err(AuthError::Denied) }
        }
    }

    #[test]
    fn pam_is_wired_up_and_refuses_without_touching_real_accounts() {
        // A service name that has no file in /etc/pam.d falls back to PAM's "other" policy, which denies everything: this
        // exercises pam_start / conversation / pam_authenticate / pam_end for real without any chance of locking an
        // account out (no pam_faillock) or of accepting a wrong password.
        let r = authenticate("glass-test-no-such-service", "glass-test-nobody", "hunter2");
        assert!(matches!(r, Err(AuthError::Denied) | Err(AuthError::Unavailable(_))), "{r:?}");
        assert!(r.is_err(), "the 'other' policy must never accept");
    }
    #[test]
    fn nul_bytes_are_never_a_valid_password() {
        assert_eq!(authenticate("glass-test-no-such-service", "u", "a\0b"), Err(AuthError::Denied));
    }
    #[test]
    fn the_fake_authenticator_behaves() {
        let f = Fake("sesame");
        assert_eq!(f.check("u", "sesame"), Ok(()));
        assert_eq!(f.check("u", "nope"), Err(AuthError::Denied));
    }
}
