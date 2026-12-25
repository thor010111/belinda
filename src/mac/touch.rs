//! Keeps AppKit able to find the fingers in touchpad events.
//!
//! AppKit looks up the touchpad an event came from in a list of its own, and finds no touches when it is missing there.
//! macOS makes a new device whenever the Mac wakes, and the list does not always keep up: from then on every gesture
//! event is empty until the process starts again. Going through the removal and arrival of the devices once more makes
//! AppKit read them anew. None of this is public, so everything is looked up first and may be missing.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, sel};
use objc2_foundation::{NSArray, NSDictionary, NSNotification, NSString};
use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

type Info = NSDictionary<NSString, AnyObject>;

fn symbol(name: &CStr) -> Option<NonNull<c_void>> {
    // SAFETY: the name is a C string; looking up a symbol has no other requirements.
    NonNull::new(unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) })
}

/// Makes AppKit read the touchpads anew. Main thread only.
pub fn reconnect() -> Result<(), &'static str> {
    let class = AnyClass::get(c"NSTouchDevice").ok_or("AppKit has no touch devices")?;
    let known = [sel!(touchDevices), sel!(_touchDeviceRemoved:), sel!(_touchDeviceAdded:)];
    if !known.iter().all(|s| class.metaclass().responds_to(*s)) {
        return Err("AppKit handles touch devices differently");
    }
    let key = symbol(c"_mthid_kMTHIDPropertyDeviceID").ok_or("no key for the device")?;
    let list = symbol(c"_mthid_copyAvailableDevicesInfo").ok_or("no list of devices")?;
    // SAFETY: the symbols are a string constant and a function that returns a retained array of dictionaries, or null.
    // The methods exist, and take the notification AppKit gets from MultitouchSupport.
    unsafe {
        let key = key.cast::<Option<&'static NSString>>().read().ok_or("no key for the device")?;
        let list = std::mem::transmute::<NonNull<c_void>, unsafe extern "C" fn() -> *mut NSArray<Info>>(list);
        let devices = Retained::from_raw(list()).ok_or("no touchpad")?;
        // Builds the list if nobody has asked for it yet.
        let _: Option<Retained<AnyObject>> = msg_send![class, touchDevices];
        for device in devices.iter() {
            let Some(id) = device.objectForKey(key) else { continue };
            let info = NSDictionary::from_slices(&[key], &[&*id]);
            let name = NSString::from_str("BelindaTouchDevice");
            let change = NSNotification::notificationWithName_object_userInfo(
                &name,
                None,
                Some(info.cast_unchecked::<AnyObject, AnyObject>()),
            );
            let _: () = msg_send![class, _touchDeviceRemoved: &*change];
            let _: () = msg_send![class, _touchDeviceAdded: &*change];
        }
    }
    Ok(())
}

/// How many touchpads AppKit knows.
pub fn devices() -> Option<usize> {
    let class = AnyClass::get(c"NSTouchDevice").filter(|c| c.metaclass().responds_to(sel!(touchDevices)))?;
    // SAFETY: the method exists and returns an array.
    let devices: Option<Retained<NSArray>> = unsafe { msg_send![class, touchDevices] };
    devices.map(|d| d.count())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Also holds on a machine without a touchpad.
    #[test]
    fn reconnecting_leaves_every_touchpad_in_the_list() {
        let before = devices();
        println!("{before:?} {:?} {:?}", reconnect(), devices());
        assert!(before.is_some());
        assert_eq!(devices(), before);
    }
}
