//! The speakers there are and the apps that make sound now. A thread of its own reads them while the
//! panel of now is open; Windows calls it when they change, so nothing is asked again and again.

use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, PROPERTYKEY, S_OK, WPARAM};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, Ref, Result, implement, interface};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub id: String,
    pub name: String,
    /// Worn on the head.
    pub phones: bool,
    /// What plays goes there.
    pub used: bool,
}

/// One stream of one process, as Windows lists them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub exe: String,
    pub name: String,
    pub level: f32,
    pub muted: bool,
    pub active: bool,
}

/// One row: all streams of a program together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    pub exe: String,
    pub name: String,
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sounds {
    pub outputs: Vec<Output>,
    pub apps: Vec<App>,
}

/// The programs that make sound now, each once, by name. One with several streams is as loud as its
/// loudest, and muted when all are.
pub fn apps(all: &[Session]) -> Vec<App> {
    let mut out: Vec<App> = Vec::new();
    for s in all.iter().filter(|s| s.active && !s.exe.is_empty()) {
        match out.iter_mut().find(|a| a.exe.eq_ignore_ascii_case(&s.exe)) {
            Some(a) => (a.level, a.muted) = (a.level.max(s.level), a.muted && s.muted),
            None => out.push(App { exe: s.exe.clone(), name: s.name.clone(), level: s.level, muted: s.muted }),
        }
    }
    out.sort_by_cached_key(|a| a.name.to_lowercase());
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Plays on this one from now on.
    Use(String),
    Level(String, f32),
    Mute(String, bool),
}

enum Msg {
    Changed,
    Do(Do),
    Close,
}

/// What was read, with the icons of programs not told of before.
type Read = (Sounds, Vec<(String, shelldata::Image)>);
static NOW: Mutex<Option<Read>> = Mutex::new(None);

pub fn take() -> Option<Read> {
    NOW.lock().ok()?.take()
}

/// Reads until it is let go of.
pub struct Listener(Sender<Msg>);

impl Listener {
    pub fn open(hwnd: HWND, msg: u32) -> Self {
        let (tx, rx) = channel();
        let (own, to) = (tx.clone(), hwnd.0 as isize);
        std::thread::spawn(move || {
            // SAFETY: COM of this thread, balanced once everything of it is dropped.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let _ = listen(own, &rx, to, msg);
            if com {
                // SAFETY: as above.
                unsafe { CoUninitialize() };
            }
        });
        Self(tx)
    }

    pub fn act(&self, what: Do) {
        let _ = self.0.send(Msg::Do(what));
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.0.send(Msg::Close);
    }
}

/// Our own changes carry this, and are not told back to us.
const OURS: GUID = GUID::from_u128(0x6d0c1a7e_5b0f_4c59_9a2e_3f1d8a7b2c41);

#[implement(IAudioSessionEvents, IAudioSessionNotification, IMMNotificationClient)]
struct Sink(Sender<Msg>);

impl Sink {
    fn changed(&self) -> Result<()> {
        let _ = self.0.send(Msg::Changed);
        Ok(())
    }

    fn unless_ours(&self, by: *const GUID) -> Result<()> {
        // SAFETY: Windows gives the context the change was made with, or null.
        if unsafe { by.as_ref() } == Some(&OURS) { Ok(()) } else { self.changed() }
    }
}

impl IAudioSessionEvents_Impl for Sink_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnSimpleVolumeChanged(&self, _: f32, _: windows_core::BOOL, by: *const GUID) -> Result<()> { self.unless_ours(by) }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> { Ok(()) }
    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> { self.changed() }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> { self.changed() }
}

impl IAudioSessionNotification_Impl for Sink_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> { self.changed() }
}

impl IMMNotificationClient_Impl for Sink_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> { self.changed() }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { self.changed() }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { self.changed() }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> { self.changed() }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> { Ok(()) }
}

/// What every sound switcher uses to choose the speakers; only the one call of it is named.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn mix_format(&self) -> HRESULT;
    unsafe fn device_format(&self) -> HRESULT;
    unsafe fn reset_device_format(&self) -> HRESULT;
    unsafe fn set_device_format(&self) -> HRESULT;
    unsafe fn processing_period(&self) -> HRESULT;
    unsafe fn set_processing_period(&self) -> HRESULT;
    unsafe fn share_mode(&self) -> HRESULT;
    unsafe fn set_share_mode(&self) -> HRESULT;
    unsafe fn property(&self) -> HRESULT;
    unsafe fn set_property(&self) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

fn choose(id: &str) -> Result<()> {
    let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
    // SAFETY: a COM object of this thread and a string that ends.
    unsafe {
        let config: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
        for role in [eConsole, eMultimedia, eCommunications] {
            config.set_default_endpoint(PCWSTR(id.as_ptr()), role).ok()?;
        }
    }
    Ok(())
}

/// The words of a string Windows made for us, which is then given back.
pub fn taken(p: PWSTR) -> String {
    // SAFETY: a string of COM's memory, freed once.
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

fn outputs(all: &IMMDeviceEnumerator) -> Result<Vec<Output>> {
    let mut out = Vec::new();
    // SAFETY: COM objects of this thread.
    unsafe {
        let used = all.GetDefaultAudioEndpoint(eRender, eConsole).and_then(|d| d.GetId()).map(taken).unwrap_or_default();
        let list = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..list.GetCount()? {
            let device = list.Item(i)?;
            let id = taken(device.GetId()?);
            let store = device.OpenPropertyStore(STGM_READ)?;
            let name = store.GetValue(&PKEY_Device_FriendlyName)?.to_string();
            let form = store.GetValue(&PKEY_AudioEndpoint_FormFactor).ok().and_then(|v| u32::try_from(&v).ok());
            let phones = form.is_some_and(|f| f == Headphones.0 as u32 || f == Headset.0 as u32);
            out.push(Output { used: id == used, id, name, phones });
        }
    }
    Ok(out)
}

fn program(pid: u32) -> Option<String> {
    // SAFETY: a handle of our own, closed again, and a buffer of the length told.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let got = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        got.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

struct Stream {
    control: IAudioSessionControl2,
    session: Session,
}

/// The streams of the speakers in use, each telling `events` of its changes.
fn streams(manager: &IAudioSessionManager2, events: &IAudioSessionEvents) -> Result<Vec<Stream>> {
    let mut out = Vec::new();
    // SAFETY: COM objects of this thread.
    unsafe {
        let list = manager.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let control: IAudioSessionControl2 = list.GetSession(i)?.cast()?;
            if control.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let Some(exe) = control.GetProcessId().ok().and_then(program) else { continue };
            let volume: ISimpleAudioVolume = control.cast()?;
            let given = control.GetDisplayName().map(taken).unwrap_or_default();
            let name = if given.is_empty() || given.starts_with('@') {
                let file = std::path::Path::new(&exe).file_stem().unwrap_or_default().to_string_lossy().into_owned();
                crate::art::called(file, &exe)
            } else {
                given
            };
            let session = Session {
                exe,
                name,
                level: volume.GetMasterVolume().unwrap_or(1.0),
                muted: volume.GetMute().is_ok_and(|m| m.as_bool()),
                active: control.GetState() == Ok(AudioSessionStateActive),
            };
            if control.RegisterAudioSessionNotification(events).is_ok() {
                out.push(Stream { control, session });
            }
        }
    }
    Ok(out)
}

fn set(all: &[Stream], exe: &str, what: impl Fn(&ISimpleAudioVolume) -> Result<()>) {
    for s in all.iter().filter(|s| s.session.exe.eq_ignore_ascii_case(exe)) {
        if let Ok(volume) = s.control.cast::<ISimpleAudioVolume>() {
            let _ = what(&volume);
        }
    }
}

fn listen(tx: Sender<Msg>, rx: &Receiver<Msg>, to: isize, msg: u32) -> Result<()> {
    let sink: IMMNotificationClient = Sink(tx).into();
    let events: IAudioSessionEvents = sink.cast()?;
    let added: IAudioSessionNotification = sink.cast()?;
    // SAFETY: COM objects of this thread; what is registered is let go of below.
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    // SAFETY: as above.
    unsafe { devices.RegisterEndpointNotificationCallback(&sink)? };
    let mut faced = HashSet::new();
    let mut open = true;
    while open {
        // SAFETY: as above.
        let manager = unsafe {
            devices.GetDefaultAudioEndpoint(eRender, eConsole).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
        }
        .ok();
        let mut all = Vec::new();
        if let Some(manager) = &manager {
            // SAFETY: as above. The list is read after, so that no new stream slips between.
            let _ = unsafe { manager.RegisterSessionNotification(&added) };
            all = streams(manager, &events).unwrap_or_default();
        }
        let sessions: Vec<Session> = all.iter().map(|s| s.session.clone()).collect();
        let sounds = Sounds { outputs: outputs(&devices).unwrap_or_default(), apps: apps(&sessions) };
        let faces: Vec<_> = sounds
            .apps
            .iter()
            .filter(|a| faced.insert(a.exe.clone()))
            .filter_map(|a| Some((a.exe.clone(), shelldata::icons::icon_for_path(&a.exe, 32)?)))
            .collect();
        if let Ok(mut now) = NOW.lock() {
            let mut faces = faces;
            faces.extend(now.take().map(|n| n.1).unwrap_or_default());
            *now = Some((sounds, faces));
        }
        // SAFETY: a post without pointers to our own window, which may be gone.
        let _ = unsafe { PostMessageW(Some(HWND(to as _)), msg, WPARAM(0), LPARAM(0)) };
        // Sleeps until something is to be done or changed; of a drag only where it got to counts.
        let mut again = false;
        while open && !again {
            let Ok(first) = rx.recv() else { break };
            let mut waiting = vec![first];
            waiting.extend(rx.try_iter());
            let mut levels: Vec<(String, f32)> = Vec::new();
            for m in waiting {
                match m {
                    Msg::Changed => again = true,
                    Msg::Close => open = false,
                    Msg::Do(Do::Level(exe, v)) => {
                        levels.retain(|l| l.0 != exe);
                        levels.push((exe, v));
                    }
                    Msg::Do(Do::Mute(exe, on)) => set(&all, &exe, |s| {
                        // SAFETY: as above.
                        unsafe { s.SetMute(on, &OURS) }
                    }),
                    Msg::Do(Do::Use(id)) => {
                        let _ = choose(&id);
                        again = true;
                    }
                }
            }
            for (exe, v) in levels {
                set(&all, &exe, |s| {
                    // SAFETY: as above. Turning it up ends a mute.
                    unsafe {
                        s.SetMasterVolume(v.clamp(0.0, 1.0), &OURS)?;
                        if v > 0.0 { s.SetMute(false, &OURS) } else { Ok(()) }
                    }
                });
            }
        }
        // SAFETY: as above.
        unsafe {
            for s in &all {
                let _ = s.control.UnregisterAudioSessionNotification(&events);
            }
            if let Some(manager) = &manager {
                let _ = manager.UnregisterSessionNotification(&added);
            }
        }
    }
    // SAFETY: as above.
    unsafe { devices.UnregisterEndpointNotificationCallback(&sink) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(exe: &str, name: &str, level: f32, muted: bool, active: bool) -> Session {
        Session { exe: exe.into(), name: name.into(), level, muted, active }
    }

    #[test]
    fn a_program_is_one_row_and_only_while_it_sounds() {
        let all = [
            s(r"C:\m\music.exe", "Music", 0.4, true, true),
            s(r"C:\M\MUSIC.EXE", "Music", 0.7, false, true),
            s(r"C:\a\game.exe", "A game", 1.0, true, true),
            s(r"C:\q\quiet.exe", "Quiet", 1.0, false, false),
            s("", "Gone", 1.0, false, true),
        ];
        let rows: Vec<_> = apps(&all).into_iter().map(|a| (a.name, a.level, a.muted)).collect();
        assert_eq!(rows, [("A game".to_string(), 1.0, true), ("Music".to_string(), 0.7, false)]);
    }
}
