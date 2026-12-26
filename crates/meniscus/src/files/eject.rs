//! Taking a USB drive or a card out safely: Windows is asked to let go of the device.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, STORAGE_BUS_TYPE, BusTypeSd, BusTypeUsb};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::*;
use windows_core::{HSTRING, PCWSTR};

/// For the test pictures, which have no such drive to show.
pub static PRETEND: AtomicBool = AtomicBool::new(false);

/// Whether a drive on this bus is offered: never the one Windows runs from.
fn offered(bus: STORAGE_BUS_TYPE, root: &str, system: &str) -> bool {
    [BusTypeUsb, BusTypeSd].contains(&bus) && !root.trim_end_matches('\\').eq_ignore_ascii_case(system)
}

/// A handle that may ask about a device and nothing else.
fn open(path: &str) -> Option<HANDLE> {
    // SAFETY: a terminated name; the caller closes the handle.
    unsafe { CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) }.ok()
}

/// Asks the device something, the answer into `out`.
fn ask<T, U>(path: &str, code: u32, give: Option<&T>, out: &mut U) -> bool {
    let Some(h) = open(path) else { return false };
    let mut got = 0;
    // SAFETY: both buffers are of the sizes told; the handle is ours and closed here.
    unsafe {
        let done = DeviceIoControl(h, code, give.map(|g| std::ptr::from_ref(g).cast()), give.map_or(0, |_| size_of::<T>() as u32), Some(std::ptr::from_mut(out).cast()), size_of::<U>() as u32, Some(&mut got), None);
        let _ = CloseHandle(h);
        done.is_ok()
    }
}

/// `E:\` as a volume to talk to.
fn volume(root: &str) -> String {
    format!(r"\\.\{}", root.trim_end_matches('\\'))
}

/// Whether the drive is one to take out.
pub fn ejectable(root: &str) -> bool {
    if PRETEND.load(Relaxed) {
        return true;
    }
    #[repr(C, align(8))]
    struct Told([u8; 1024]);
    let query = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, ..Default::default() };
    let mut told = Told([0; 1024]);
    if !ask(&volume(root), IOCTL_STORAGE_QUERY_PROPERTY, Some(&query), &mut told) {
        return false;
    }
    // SAFETY: the buffer begins with this structure, which holds only plain numbers.
    let bus = unsafe { (*told.0.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>()).BusType };
    offered(bus, root, &std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()))
}

fn number(path: &str) -> Option<(u32, u32)> {
    let mut n = STORAGE_DEVICE_NUMBER::default();
    ask::<(), _>(path, IOCTL_STORAGE_GET_DEVICE_NUMBER, None, &mut n).then_some((n.DeviceType, n.DeviceNumber))
}

/// The disk of this number, as Windows' tree of devices knows it.
fn device(wanted: (u32, u32)) -> Option<u32> {
    #[repr(C, align(8))]
    struct Detail([u8; 2048]);
    // SAFETY: a list of our own, read with sized buffers and destroyed.
    unsafe {
        let all = SetupDiGetClassDevsW(Some(&GUID_DEVINTERFACE_DISK), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE).ok()?;
        let mut found = None;
        let mut face = SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
        let mut i = 0;
        while found.is_none() && SetupDiEnumDeviceInterfaces(all, None, &GUID_DEVINTERFACE_DISK, i, &mut face).is_ok() {
            i += 1;
            let mut detail = Detail([0; 2048]);
            let head = detail.0.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*head).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            let mut info = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiGetDeviceInterfaceDetailW(all, &face, Some(head), 2048, None, Some(&mut info)).is_ok() {
                let path = PCWSTR((&raw const (*head).DevicePath).cast()).to_string().unwrap_or_default();
                if number(&path) == Some(wanted) {
                    found = Some(info.DevInst);
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(all);
        found
    }
}

/// Takes the device of the drive out. False where something still uses it.
pub fn eject(root: &str) -> bool {
    let Some(disk) = number(&volume(root)).and_then(device) else { return false };
    let (mut parent, mut veto, mut by) = (0, PNP_VETO_TYPE::default(), [0u16; 260]);
    // SAFETY: a number of the tree just read, and locals to answer into. The stick is the disk's parent.
    unsafe { CM_Get_Parent(&mut parent, disk, 0) == CR_SUCCESS && CM_Request_Device_EjectW(parent, Some(&mut veto), Some(&mut by), 0) == CR_SUCCESS && veto == PNP_VETO_TYPE(0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_drives_one_can_pull_out_are_offered() {
        assert!(offered(BusTypeUsb, r"E:\", "C:") && offered(BusTypeSd, r"F:\", "C:"));
        assert!(!offered(BusTypeUsb, r"C:\", "c:") && !offered(STORAGE_BUS_TYPE(17), r"D:\", "C:"));
    }

    /// Looks only: says of each drive whether it would be offered.
    #[test]
    #[ignore = "reads the drives of this PC"]
    fn drives_are_asked_what_they_are() {
        for d in crate::files::folder::drives() {
            println!("{} {} number {:?}", d.path, ejectable(&d.path), number(&volume(&d.path)));
        }
        assert!(!ejectable(r"C:\"));
    }
}
