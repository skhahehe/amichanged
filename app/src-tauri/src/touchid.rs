//! Touch ID through Apple's LocalAuthentication framework. Nothing about the fingerprint
//! reaches the app: macOS only answers "matched" or an error code.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::msg_send;
use serde::Serialize;
use std::time::Duration;

/// LAPolicyDeviceOwnerAuthenticationWithBiometrics
const POLICY_BIOMETRICS: isize = 1;

#[derive(Debug, Serialize)]
pub struct TouchId {
    /// ready | no_fingerprints | absent | locked | passed | failed | cancelled | error
    pub status: &'static str,
    pub detail: String,
}

fn result(status: &'static str, detail: &str) -> TouchId {
    TouchId { status, detail: detail.into() }
}

fn context() -> Option<Retained<AnyObject>> {
    let cls = AnyClass::get(c"LAContext")?;
    // SAFETY: +[LAContext new] returns an owned object.
    Some(unsafe { msg_send![cls, new] })
}

/// LAError codes: https://developer.apple.com/documentation/localauthentication/laerror/code
fn from_code(code: isize) -> TouchId {
    match code {
        -1 => result("failed", "The finger didn't match an enrolled fingerprint."),
        -2 | -4 | -9 => result("cancelled", "The Touch ID prompt was cancelled."),
        -6 => result("absent", "No Touch ID sensor was found."),
        // Not proof of a sensor: a sensorless VM (GitHub's macOS 26 runner) answers -7 too.
        -7 => result("no_fingerprints", "Not confirmed: no fingerprint is set up, so macOS can't show whether the sensor works. Add one in System Settings → Touch ID & Password, then test it."),
        -8 => result("locked", "Touch ID is locked after too many tries. Unlock with the password, then test again."),
        c => TouchId { status: "error", detail: format!("Touch ID error {c}.") },
    }
}

unsafe fn error_code(err: *mut AnyObject) -> isize {
    if err.is_null() { 0 } else { msg_send![&*err, code] }
}

/// Can a finger test run? Only an enrolled fingerprint confirms a sensor. Shows no prompt.
pub fn status() -> TouchId {
    let Some(ctx) = context() else { return result("absent", "LocalAuthentication is unavailable.") };
    let mut err: *mut AnyObject = std::ptr::null_mut();
    // SAFETY: documented selector; `err` is an out-parameter.
    let ok: bool = unsafe { msg_send![&ctx, canEvaluatePolicy: POLICY_BIOMETRICS, error: &mut err] };
    if ok {
        return result("ready", "Touch ID sensor found and a fingerprint is set up.");
    }
    from_code(unsafe { error_code(err) })
}

/// Shows the system Touch ID prompt and waits (up to 60 s) for a finger.
pub fn test() -> TouchId {
    let Some(ctx) = context() else { return result("absent", "LocalAuthentication is unavailable.") };
    let (tx, rx) = std::sync::mpsc::channel();
    let reply = RcBlock::new(move |ok: Bool, err: *mut AnyObject| {
        let _ = tx.send(if ok.as_bool() { 0 } else { unsafe { error_code(err) }.min(-1) });
    });
    let reason = c"check that the Touch ID sensor reads your finger";
    // SAFETY: documented selectors; the block and context outlive the call (we wait below).
    unsafe {
        let reason: Retained<AnyObject> = msg_send![AnyClass::get(c"NSString").unwrap(), stringWithUTF8String: reason.as_ptr()];
        let _: () = msg_send![&ctx, evaluatePolicy: POLICY_BIOMETRICS, localizedReason: &*reason, reply: &*reply];
    }
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(0) => result("passed", "Touch ID read the finger and matched it."),
        Ok(code) => from_code(code),
        Err(_) => result("cancelled", "No finger within 60 seconds."),
    }
}
