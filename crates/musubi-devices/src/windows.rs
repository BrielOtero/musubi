//! What Windows knows of a device besides its HID collections.

use std::ffi::CStr;

use windows_sys::{
    Win32::{
        Devices::{
            DeviceQuery::{
                DEV_OBJECT_TYPE, DevFreeObjectProperties, DevGetObjectProperties,
                DevObjectTypeDevice, DevObjectTypeDeviceContainer, DevObjectTypeDeviceInterface,
                DevQueryFlagNone,
            },
            Properties::{
                DEVPKEY_Device_ContainerId, DEVPKEY_Device_InstanceId,
                DEVPKEY_DeviceContainer_IsConnected, DEVPROP_STORE_SYSTEM, DEVPROP_TYPE_BOOLEAN,
                DEVPROP_TYPE_GUID, DEVPROP_TYPE_STRING, DEVPROPCOMPKEY, DEVPROPERTY,
            },
        },
        Foundation::DEVPROPKEY,
    },
    core::GUID,
};

/// Whether the device at `path` is connected. Windows keeps a paired Bluetooth mouse's
/// collections listed while it is off or away, and only its device container says which; where
/// that cannot be read, it counts as connected.
pub fn connected(path: &CStr) -> bool {
    container(path)
        .and_then(|id| {
            property(
                DevObjectTypeDeviceContainer,
                &id,
                DEVPKEY_DeviceContainer_IsConnected,
                |found| {
                    (found.Type == DEVPROP_TYPE_BOOLEAN
                        && found.BufferSize >= 1
                        && !found.Buffer.is_null())
                    // SAFETY: a boolean property holds at least one byte.
                    .then(|| unsafe { *found.Buffer.cast::<u8>() } != 0)
                },
            )
        })
        .unwrap_or(true)
}

/// The device container the interface at `path` belongs to: the whole mouse, as Settings
/// shows it.
fn container(path: &CStr) -> Option<Vec<u16>> {
    let interface = wide(&path.to_string_lossy());
    let instance = property(
        DevObjectTypeDeviceInterface,
        &interface,
        DEVPKEY_Device_InstanceId,
        text,
    )?;
    let id = property(
        DevObjectTypeDevice,
        &instance,
        DEVPKEY_Device_ContainerId,
        |found| {
            (found.Type == DEVPROP_TYPE_GUID
                && found.BufferSize as usize >= size_of::<GUID>()
                && !found.Buffer.is_null())
            // SAFETY: a GUID property holds a GUID, not necessarily aligned.
            .then(|| unsafe { found.Buffer.cast::<GUID>().read_unaligned() })
        },
    )?;
    Some(wide(&braced(&id)))
}

/// One property of the object `id` (ending in a nul), read by `read` while Windows holds it.
fn property<T>(
    kind: DEV_OBJECT_TYPE,
    id: &[u16],
    key: DEVPROPKEY,
    read: impl FnOnce(&DEVPROPERTY) -> Option<T>,
) -> Option<T> {
    let wanted = DEVPROPCOMPKEY {
        Key: key,
        Store: DEVPROP_STORE_SYSTEM,
        LocaleName: std::ptr::null(),
    };
    let (mut count, mut found) = (0_u32, std::ptr::null_mut());
    // SAFETY: `id` ends in a nul, and what comes back is freed below once read.
    let status = unsafe {
        DevGetObjectProperties(
            kind,
            id.as_ptr(),
            DevQueryFlagNone as u32,
            1,
            &wanted,
            &mut count,
            &mut found,
        )
    };
    if status < 0 || found.is_null() {
        return None;
    }
    // SAFETY: Windows gave `count` properties at `found`, valid until freed.
    let properties = unsafe { std::slice::from_raw_parts(found, count as usize) };
    let value = properties
        .iter()
        .find(|found| same(&found.CompKey.Key, &key))
        .and_then(read);
    // SAFETY: as Windows gave them, freed once.
    unsafe { DevFreeObjectProperties(count, found) };
    value
}

fn text(found: &DEVPROPERTY) -> Option<Vec<u16>> {
    if found.Type != DEVPROP_TYPE_STRING || found.Buffer.is_null() {
        return None;
    }
    let units = found.BufferSize as usize / 2;
    // SAFETY: a string property holds `BufferSize` bytes of UTF-16 with its nul.
    let text = unsafe { std::slice::from_raw_parts(found.Buffer.cast::<u16>(), units) };
    text.contains(&0).then(|| text.to_vec())
}

fn same(a: &DEVPROPKEY, b: &DEVPROPKEY) -> bool {
    let guid = |key: &DEVPROPKEY| {
        let g = key.fmtid;
        (g.data1, g.data2, g.data3, g.data4)
    };
    a.pid == b.pid && guid(a) == guid(b)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn braced(id: &GUID) -> String {
    let d = id.data4;
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        id.data1, id.data2, id.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}
