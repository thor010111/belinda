//! A small safe wrapper around the Accessibility API. Every call is a round trip to the application, so none of them
//! belong on the main thread.

use crate::geometry::{Rect, WindowId};
use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFArray, CFBoolean, CFRetained, CFString, CFType, CGPoint, CGSize};
use std::ffi::c_void;
use std::ptr::NonNull;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    /// Private, but the only way from an element to its window number. Every macOS window manager relies on it.
    fn _AXUIElementGetWindow(element: &AXUIElement, id: *mut WindowId) -> AXError;
}

#[derive(Clone)]
pub struct Element(CFRetained<AXUIElement>);

impl PartialEq for Element {
    fn eq(&self, other: &Self) -> bool {
        let (a, b): (&CFType, &CFType) = (self.0.as_ref(), other.0.as_ref());
        a == b
    }
}

fn check(error: AXError) -> Result<(), AXError> {
    if error == AXError::Success { Ok(()) } else { Err(error) }
}

impl Element {
    pub fn application(pid: i32) -> Element {
        // SAFETY: any process ID is allowed; calls on a dead one return errors.
        let element = unsafe { AXUIElement::new_application(pid) };
        // SAFETY: plain setter. Bounds how long a hung application can hold up its thread.
        unsafe { element.set_messaging_timeout(1.0) };
        Element(element)
    }

    pub fn retain(element: NonNull<AXUIElement>) -> Element {
        // SAFETY: observer callbacks pass a valid element, retained here to outlive the callback.
        Element(unsafe { CFRetained::retain(element) })
    }

    pub fn raw(&self) -> &AXUIElement {
        &self.0
    }

    pub fn get(&self, attribute: &str) -> Result<CFRetained<CFType>, AXError> {
        let mut value: *const CFType = std::ptr::null();
        // SAFETY: `value` is a valid place for the result, which we own on success.
        check(unsafe { self.0.copy_attribute_value(&CFString::from_str(attribute), NonNull::from(&mut value)) })?;
        let value = NonNull::new(value.cast_mut()).ok_or(AXError::NoValue)?;
        // SAFETY: copied values are returned retained.
        Ok(unsafe { CFRetained::from_raw(value) })
    }

    pub fn set(&self, attribute: &str, value: &CFType) -> Result<(), AXError> {
        // SAFETY: the application checks the value's type itself.
        check(unsafe { self.0.set_attribute_value(&CFString::from_str(attribute), value) })
    }

    pub fn flag(&self, attribute: &str) -> Option<bool> {
        self.get(attribute).ok()?.downcast_ref::<CFBoolean>().map(|b| b.as_bool())
    }

    pub fn set_flag(&self, attribute: &str, value: bool) -> Result<(), AXError> {
        self.set(attribute, CFBoolean::new(value).as_ref())
    }

    pub fn text(&self, attribute: &str) -> Option<String> {
        self.get(attribute).ok()?.downcast_ref::<CFString>().map(|s| s.to_string())
    }

    pub fn element(&self, attribute: &str) -> Option<Element> {
        self.get(attribute).ok()?.downcast::<AXUIElement>().ok().map(Element)
    }

    pub fn settable(&self, attribute: &str) -> bool {
        let mut settable = 0u8;
        // SAFETY: `settable` is a valid place for the result.
        let error =
            unsafe { self.0.is_attribute_settable(&CFString::from_str(attribute), NonNull::from(&mut settable)) };
        error == AXError::Success && settable != 0
    }

    pub fn perform(&self, action: &str) -> Result<(), AXError> {
        // SAFETY: unknown actions return an error.
        check(unsafe { self.0.perform_action(&CFString::from_str(action)) })
    }

    pub fn windows(&self) -> Result<Vec<Element>, AXError> {
        let list = self.get("AXWindows")?.downcast::<CFArray>().map_err(|_| AXError::Failure)?;
        // SAFETY: every member of a CFArray returned by the Accessibility API is a CFType.
        let list = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(list) };
        Ok(list.iter().filter_map(|w| w.downcast::<AXUIElement>().ok()).map(Element).collect())
    }

    pub fn window_id(&self) -> Option<WindowId> {
        let mut id = 0;
        // SAFETY: `id` is a valid place for the result.
        let error = unsafe { _AXUIElementGetWindow(&self.0, &mut id) };
        (error == AXError::Success && id != 0).then_some(id)
    }

    fn value<T: Default>(&self, attribute: &str, kind: AXValueType) -> Option<T> {
        let value = self.get(attribute).ok()?;
        let value = value.downcast_ref::<AXValue>()?;
        let mut out = T::default();
        // SAFETY: callers pair `kind` with the matching struct, and AXValueGetValue checks it against the value.
        unsafe { value.value(kind, NonNull::from(&mut out).cast::<c_void>()) }.then_some(out)
    }

    pub fn frame(&self) -> Option<Rect> {
        let position: CGPoint = self.value("AXPosition", AXValueType::CGPoint)?;
        let size: CGSize = self.value("AXSize", AXValueType::CGSize)?;
        Some(Rect::new(position.x, position.y, size.width, size.height))
    }

    fn set_value<T>(&self, attribute: &str, kind: AXValueType, mut value: T) -> Result<(), AXError> {
        // SAFETY: callers pair `kind` with the matching struct, which AXValueCreate copies.
        let value =
            unsafe { AXValue::new(kind, NonNull::from(&mut value).cast::<c_void>()) }.ok_or(AXError::Failure)?;
        self.set(attribute, value.as_ref())
    }

    pub fn set_position(&self, x: f64, y: f64) -> Result<(), AXError> {
        self.set_value("AXPosition", AXValueType::CGPoint, CGPoint { x, y })
    }

    pub fn set_size(&self, width: f64, height: f64) -> Result<(), AXError> {
        self.set_value("AXSize", AXValueType::CGSize, CGSize { width, height })
    }
}
