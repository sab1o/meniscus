//! H.265 for Windows that has no codec for it, as many a camera, drone and phone films in it. It is one of Media
//! Foundation's transforms, known to this process alone, and has the graphics card do the decoding.

mod card;
mod read;

use card::{Card, MORE, Shown, made_of};
use read::Sets;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER, HANDLE};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows_core::{BOOL, Error, GUID, IUnknown, Interface, Ref, Result, implement};

/// As many pictures at most are with whoever shows them.
const LENT: u32 = 32;

/// How many pictures came from here.
#[cfg(test)]
static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Whether our local decoder has been registered in this process (kept alive by its own `MFStartup` reference).
static OWNED: AtomicBool = AtomicBool::new(false);
static REGISTER: Mutex<()> = Mutex::new(());

/// Has this process decode H.265 with `dev` where Windows cannot. After Media Foundation was started.
/// Returns whether our decoder is registered.
pub fn ready(dev: &ID3D11Device) -> bool {
    let _guard = REGISTER.lock().unwrap_or_else(PoisonError::into_inner);
    if OWNED.load(Relaxed) {
        return true;
    }
    if !windows_can() && card::can(dev) && register().is_ok() {
        return true;
    }
    false
}

/// Registers our decoder even when Windows listed one of its own, after that one failed.
/// Returns true if our decoder was newly registered and the caller should try again.
pub fn fallback(dev: &ID3D11Device) -> bool {
    let _guard = REGISTER.lock().unwrap_or_else(PoisonError::into_inner);
    if OWNED.load(Relaxed) || !card::can(dev) {
        return false;
    }
    register().is_ok()
}

fn register() -> Result<()> {
    // SAFETY: one process-lifetime MFStartup keeps MFTRegisterLocal registered even if every engine shuts down.
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE)? };
    if let Err(e) = known() {
        // SAFETY: balances the startup above on failure.
        unsafe { let _ = MFShutdown(); }
        return Err(e);
    }
    OWNED.store(true, Relaxed);
    Ok(())
}

fn windows_can() -> bool {
    let what = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_HEVC };
    let (mut all, mut n) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
    let how = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER;
    // SAFETY: what is listed is let go of, one by one, and then the list.
    unsafe {
        if MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, how, Some(&what), None, &mut all, &mut n).is_err() {
            return false;
        }
        (0..n as usize).for_each(|i| drop((*all.add(i)).take()));
        windows::Win32::System::Com::CoTaskMemFree(Some(all.cast_const().cast()));
    }
    n > 0
}

fn known() -> Result<()> {
    let video = |sub| MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: sub };
    let maker: IClassFactory = Maker.into();
    let (from, to) = ([video(MFVideoFormat_HEVC), video(MFVideoFormat_HEVC_ES)], [video(MFVideoFormat_NV12), video(MFVideoFormat_P010)]);
    // SAFETY: lists of our own, copied by the call.
    unsafe { MFTRegisterLocal(&maker, &MFT_CATEGORY_VIDEO_DECODER, windows_core::w!("Meniscus H.265"), MFT_ENUM_FLAG_SYNCMFT.0 as u32, Some(&from), Some(&to)) }
}

#[implement(IClassFactory)]
struct Maker;

impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, what: *const GUID, to: *mut *mut core::ffi::c_void) -> Result<()> {
        if !outer.is_null() {
            return Err(windows::Win32::Foundation::CLASS_E_NOAGGREGATION.into());
        }
        let made: IMFTransform = Decoder { is: Mutex::new(Is::new()?) }.into();
        // SAFETY: the caller's pointers, as COM has them.
        unsafe { made.query(what, to).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

#[implement(IMFTransform)]
struct Decoder {
    is: Mutex<Is>,
}

struct Is {
    about: IMFAttributes,
    wants: IMFAttributes,
    from: Option<IMFMediaType>,
    to: Option<IMFMediaType>,
    sets: Sets,
    manager: Option<IMFDXGIDeviceManager>,
    card: Option<Card>,
    /// What the pictures handed on are made in, and what that was made for.
    room: Option<(IMFVideoSampleAllocatorEx, (u32, u32), GUID)>,
    /// The stream before pictures of another size: what is handed on has it.
    says: Option<((u32, u32), GUID)>,
    /// Which SPS the stream is currently decoding with.
    active: Option<usize>,
    changed: bool,
    /// Pictures in a row that could not be made.
    broken: u32,
}

/// So many are left out before it gives up.
const BROKEN: u32 = 10;

fn attributes() -> Result<IMFAttributes> {
    let mut out = None;
    // SAFETY: written into a local.
    unsafe { MFCreateAttributes(&mut out, 4)? };
    out.ok_or_else(Error::empty)
}

/// A media type of the same words.
fn copy(of: &IMFMediaType) -> Result<IMFMediaType> {
    // SAFETY: objects of our own and of the caller, alive for the calls.
    unsafe {
        let new = MFCreateMediaType()?;
        of.CopyAllItems(&new)?;
        Ok(new)
    }
}

impl Is {
    fn new() -> Result<Self> {
        let (about, wants) = (attributes()?, attributes()?);
        // SAFETY: attributes of our own.
        unsafe {
            about.SetUINT32(&MF_SA_D3D11_AWARE, 1)?;
            about.SetUINT32(&MFT_SUPPORT_DYNAMIC_FORMAT_CHANGE, 1)?;
            about.SetUINT32(&MFT_DECODER_EXPOSE_OUTPUT_TYPES_IN_NATIVE_ORDER, 1)?;
        }
        Ok(Self { about, wants, from: None, to: None, sets: Sets::default(), manager: None, card: None, room: None, says: None, active: None, changed: false, broken: 0 })
    }

    fn current_stream(&self) -> Option<&read::Stream> {
        self.active.and_then(|i| self.sets.streams.get(i)?.as_ref()).or_else(|| self.sets.streams.iter().flatten().next())
    }

    /// How large the pictures are and what they are made of, as far as is known.
    fn shape(&self) -> Option<((u32, u32), GUID)> {
        if let Some(s) = self.says {
            return Some(s);
        }
        if let Some(s) = self.current_stream() {
            return Some((s.size(), kind_of(s)?));
        }
        // SAFETY: a plain question.
        let v = unsafe { self.from.as_ref()?.GetUINT64(&MF_MT_FRAME_SIZE) }.ok()?;
        Some((((v >> 32) as u32, v as u32), MFVideoFormat_NV12))
    }

    fn gives(&self) -> Result<IMFMediaType> {
        let from = self.from.as_ref().ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        let ((w, h), kind) = self.shape().ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        let stride = w * if kind == MFVideoFormat_P010 { 2 } else { 1 };
        let bytes = stride * h * 3 / 2;
        // SAFETY: a type of our own; what the stream says of its time, shape and colours is passed on.
        unsafe {
            let new = MFCreateMediaType()?;
            new.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            new.SetGUID(&MF_MT_SUBTYPE, &kind)?;
            new.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(w) << 32 | u64::from(h))?;
            new.SetUINT32(&MF_MT_DEFAULT_STRIDE, stride)?;
            new.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            new.SetUINT32(&MF_MT_SAMPLE_SIZE, bytes)?;
            new.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            new.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            for key in [MF_MT_FRAME_RATE, MF_MT_PIXEL_ASPECT_RATIO] {
                if let Ok(v) = from.GetUINT64(&key) {
                    new.SetUINT64(&key, v)?;
                }
            }
            let s = self.current_stream();
            if let Some(s) = s {
                new.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, if s.full { MFNominalRange_0_255 } else { MFNominalRange_16_235 }.0 as u32)?;
                if let Some(c) = s.colours {
                    let known = [
                        (MF_MT_VIDEO_PRIMARIES, match c[0] { 1 => 2, 5 | 6 => if c[0] == 5 { 4 } else { 5 }, 9 => 9, 12 => 11, _ => 0 }),
                        (MF_MT_TRANSFER_FUNCTION, match c[1] { 1 | 6 | 14 | 15 => 5, 13 => 7, 16 => 15, 18 => 16, _ => 0 }),
                        (MF_MT_YUV_MATRIX, match c[2] { 1 => 1, 5 | 6 => 2, 9 => 4, _ => 0 }),
                    ];
                    for (key, v) in known.iter().filter(|k| k.1 > 0) {
                        new.SetUINT32(key, *v)?;
                    }
                }
            }
            for key in [MF_MT_VIDEO_PRIMARIES, MF_MT_TRANSFER_FUNCTION, MF_MT_YUV_MATRIX, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_ROTATION, MF_MT_MAX_LUMINANCE_LEVEL, MF_MT_MAX_FRAME_AVERAGE_LUMINANCE_LEVEL] {
                if let Ok(v) = from.GetUINT32(&key) {
                    new.SetUINT32(&key, v)?;
                }
            }
            Ok(new)
        }
    }

    fn device(&self) -> Result<ID3D11Device> {
        let m = self.manager.as_ref().ok_or(MF_E_DXGI_DEVICE_NOT_INITIALIZED)?;
        // SAFETY: the handle is closed again; the device is asked for by its own name.
        unsafe {
            let at: HANDLE = m.OpenDeviceHandle()?;
            let mut dev = std::ptr::null_mut();
            let got = m.GetVideoService(at, &ID3D11Device::IID, &mut dev);
            let _ = m.CloseDeviceHandle(at);
            got?;
            Ok(ID3D11Device::from_raw(dev))
        }
    }

    fn takes(&mut self, sample: &IMFSample) -> Result<()> {
        if self.changed || self.card.as_ref().is_some_and(Card::has) {
            return Err(MORE.into());
        }
        // SAFETY: the buffer is read as long as it says, before it is unlocked.
        let bytes = unsafe {
            let all = sample.ConvertToContiguousBuffer()?;
            let (mut at, mut n) = (std::ptr::null_mut(), 0);
            all.Lock(&mut at, None, Some(&mut n))?;
            let bytes = std::slice::from_raw_parts(at, n as usize).to_vec();
            all.Unlock()?;
            bytes
        };
        // SAFETY: plain questions.
        let at = unsafe { (sample.GetSampleTime().unwrap_or(0), sample.GetSampleDuration().unwrap_or(0)) };
        let (mut head, mut parts, mut ends) = (None, Vec::new(), false);
        for part in read::parts(&bytes) {
            // Only what belongs to the picture itself, and not to another view of it.
            if part[0] & 1 == 1 || part[1] >> 3 > 0 {
                continue;
            }
            match read::kind(part) {
                0..=31 => {
                    if head.is_none() {
                        head = self.sets.head(part);
                    }
                    if head.is_some() {
                        parts.push(part);
                    }
                }
                36 | 37 => ends = true,
                _ => _ = self.sets.keep(part),
            }
        }
        let Some(head) = head else { return Ok(()) };
        let (stream, sheet) = self.sets.of(&head).ok_or(MF_E_INVALID_STREAM_DATA)?;
        self.active = Some(sheet.of);
        let now = (stream.size(), kind_of(stream).ok_or(MF_E_INVALIDMEDIATYPE)?);
        if self.card.is_none() {
            self.card = Some(Card::new(&self.device()?)?);
        }
        let moves = self.card.as_ref().is_some_and(|c| c.moves(stream));
        if self.says.is_some_and(|s| s != now) || moves {
            // The pictures from before are handed on as they were, and then those of another size begin.
            let card = self.card.as_mut().ok_or_else(Error::empty)?;
            card.drain();
            if card.has() {
                return Err(MORE.into());
            }
        }
        let told = self.says.or_else(|| self.to.as_ref().and_then(shape_of));
        if told.is_some_and(|t| t != now) {
            (self.changed, self.room) = (true, None);
        }
        self.says = Some(now);
        let card = self.card.as_mut().ok_or_else(Error::empty)?;
        match card.decode(&self.sets, &head, &parts, at) {
            Err(e) if e.code() == MORE => return Err(e),
            Err(_) if self.broken >= BROKEN => return Err(MF_E_INVALID_STREAM_DATA.into()),
            // The next one goes on.
            Err(_) => self.broken += 1,
            Ok(_) => self.broken = 0,
        }
        if ends {
            card.ends();
        }
        Ok(())
    }

    /// The next picture, in room of its own: the card goes on with the one it was made in.
    fn hands(&mut self) -> Result<IMFSample> {
        let next: Shown = self.card.as_ref().and_then(Card::next).ok_or(MF_E_TRANSFORM_NEED_MORE_INPUT)?;
        let to = self.to.clone().ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        let shape = shape_of(&to).ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?;
        let dev = self.device()?;
        // SAFETY: objects of our own, on the card they were made with. What is copied lies within both pictures.
        unsafe {
            if self.room.as_ref().is_none_or(|r| (r.1, r.2) != shape) {
                let mut made = std::ptr::null_mut();
                MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut made)?;
                let room = IMFVideoSampleAllocatorEx::from_raw(made);
                room.SetDirectXManager(self.manager.as_ref().ok_or(MF_E_DXGI_DEVICE_NOT_INITIALIZED)?)?;
                let how = attributes()?;
                let bind = self.wants.GetUINT32(&MF_SA_D3D11_BINDFLAGS).unwrap_or(D3D11_BIND_DECODER.0 as u32);
                how.SetUINT32(&MF_SA_D3D11_BINDFLAGS, bind)?;
                room.InitializeSampleAllocatorEx(1, LENT, &how, &to)?;
                self.room = Some((room, shape.0, shape.1));
            }
            let sample = self.room.as_ref().ok_or_else(Error::empty)?.0.AllocateSample()?;
            let on: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut picture = std::ptr::null_mut();
            on.GetResource(&ID3D11Texture2D::IID, &mut picture)?;
            let picture = ID3D11Texture2D::from_raw(picture);
            let (l, t, (w, h)) = (next.hidden[0], next.hidden[2], next.size);
            let part = D3D11_BOX { left: l, top: t, front: 0, right: l + w, bottom: t + h, back: 1 };
            dev.GetImmediateContext()?.CopySubresourceRegion(&picture, on.GetSubresourceIndex()?, 0, 0, 0, &next.all, next.slot, Some(&part));
            sample.SetSampleTime(next.at.0)?;
            sample.SetSampleDuration(next.at.1)?;
            if let Some(card) = &mut self.card {
                card.took();
            }
            #[cfg(test)]
            MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(sample)
        }
    }
}

fn kind_of(s: &read::Stream) -> Option<GUID> {
    let (_, format) = made_of(s)?;
    Some(if format == windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12 { MFVideoFormat_NV12 } else { MFVideoFormat_P010 })
}

fn shape_of(t: &IMFMediaType) -> Option<((u32, u32), GUID)> {
    // SAFETY: plain questions.
    let (v, kind) = unsafe { (t.GetUINT64(&MF_MT_FRAME_SIZE).ok()?, t.GetGUID(&MF_MT_SUBTYPE).ok()?) };
    Some((((v >> 32) as u32, v as u32), kind))
}

impl Decoder {
    fn is(&self) -> MutexGuard<'_, Is> {
        self.is.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn first(stream: u32) -> Result<()> {
    if stream == 0 { Ok(()) } else { Err(MF_E_INVALIDSTREAMNUMBER.into()) }
}

/// Writes where the caller wants something, which may be nowhere.
fn put<T>(to: *mut T, v: T) {
    if !to.is_null() {
        // SAFETY: the caller's own, as COM has it.
        unsafe { to.write(v) };
    }
}

#[allow(non_snake_case)]
impl IMFTransform_Impl for Decoder_Impl {
    fn GetStreamLimits(&self, in_least: *mut u32, in_most: *mut u32, out_least: *mut u32, out_most: *mut u32) -> Result<()> {
        [in_least, in_most, out_least, out_most].iter().for_each(|p| put(*p, 1));
        Ok(())
    }

    fn GetStreamCount(&self, takes: *mut u32, gives: *mut u32) -> Result<()> {
        put(takes, 1);
        put(gives, 1);
        Ok(())
    }

    fn GetStreamIDs(&self, _: u32, _: *mut u32, _: u32, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetInputStreamInfo(&self, stream: u32, to: *mut MFT_INPUT_STREAM_INFO) -> Result<()> {
        first(stream)?;
        let how = MFT_INPUT_STREAM_WHOLE_SAMPLES.0 | MFT_INPUT_STREAM_SINGLE_SAMPLE_PER_BUFFER.0;
        put(to, MFT_INPUT_STREAM_INFO { dwFlags: how as u32, ..Default::default() });
        Ok(())
    }

    fn GetOutputStreamInfo(&self, stream: u32) -> Result<MFT_OUTPUT_STREAM_INFO> {
        first(stream)?;
        let how = MFT_OUTPUT_STREAM_WHOLE_SAMPLES.0 | MFT_OUTPUT_STREAM_SINGLE_SAMPLE_PER_BUFFER.0 | MFT_OUTPUT_STREAM_FIXED_SAMPLE_SIZE.0 | MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0;
        let size = self.is().shape().map_or(0, |((w, h), k)| w * h * 3 / 2 * if k == MFVideoFormat_P010 { 2 } else { 1 });
        Ok(MFT_OUTPUT_STREAM_INFO { dwFlags: how as u32, cbSize: size, ..Default::default() })
    }

    fn GetAttributes(&self) -> Result<IMFAttributes> {
        Ok(self.is().about.clone())
    }

    fn GetInputStreamAttributes(&self, _: u32) -> Result<IMFAttributes> {
        Err(E_NOTIMPL.into())
    }

    fn GetOutputStreamAttributes(&self, stream: u32) -> Result<IMFAttributes> {
        first(stream)?;
        Ok(self.is().wants.clone())
    }

    fn DeleteInputStream(&self, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn AddInputStreams(&self, _: u32, _: *const u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetInputAvailableType(&self, stream: u32, at: u32) -> Result<IMFMediaType> {
        first(stream)?;
        let kind = [MFVideoFormat_HEVC, MFVideoFormat_HEVC_ES].get(at as usize).copied().ok_or(MF_E_NO_MORE_TYPES)?;
        // SAFETY: a type of our own.
        unsafe {
            let new = MFCreateMediaType()?;
            new.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            new.SetGUID(&MF_MT_SUBTYPE, &kind)?;
            Ok(new)
        }
    }

    fn GetOutputAvailableType(&self, stream: u32, at: u32) -> Result<IMFMediaType> {
        first(stream)?;
        let gives = self.is().gives()?;
        if at == 0 { Ok(gives) } else { Err(MF_E_NO_MORE_TYPES.into()) }
    }

    fn SetInputType(&self, stream: u32, what: Ref<IMFMediaType>, how: u32) -> Result<()> {
        first(stream)?;
        let mut is = self.is();
        let Some(what) = what.as_ref() else {
            (is.from, is.to) = (None, None);
            return Ok(());
        };
        let mut sets = Sets::default();
        // SAFETY: plain questions about the caller's type.
        unsafe {
            if what.GetGUID(&MF_MT_MAJOR_TYPE)? != MFMediaType_Video || ![MFVideoFormat_HEVC, MFVideoFormat_HEVC_ES].contains(&what.GetGUID(&MF_MT_SUBTYPE)?) {
                return Err(MF_E_INVALIDMEDIATYPE.into());
            }
            for key in [MF_MT_MPEG_SEQUENCE_HEADER, MF_MT_USER_DATA] {
                if let Ok(n) = what.GetBlobSize(&key) {
                    let mut head = vec![0; n as usize];
                    what.GetBlob(&key, &mut head, None)?;
                    read::parts(&head).iter().for_each(|p| _ = sets.keep(p));
                    if sets.streams.iter().all(Option::is_none) {
                        read::hvcc(&head).iter().for_each(|p| _ = sets.keep(p));
                    }
                    if sets.streams.iter().any(Option::is_some) {
                        break;
                    }
                }
            }
        }
        if sets.streams.iter().flatten().any(|s| kind_of(s).is_none()) {
            return Err(MF_E_INVALIDMEDIATYPE.into());
        }
        if how & MFT_SET_TYPE_TEST_ONLY.0 as u32 == 0 {
            (is.from, is.sets, is.says, is.active, is.changed) = (Some(copy(what)?), sets, None, None, false);
            (is.card, is.to, is.room) = (None, None, None);
        }
        Ok(())
    }

    fn SetOutputType(&self, stream: u32, what: Ref<IMFMediaType>, how: u32) -> Result<()> {
        first(stream)?;
        let mut is = self.is();
        let Some(what) = what.as_ref() else {
            is.to = None;
            return Ok(());
        };
        if is.from.is_none() {
            return Err(MF_E_TRANSFORM_TYPE_NOT_SET.into());
        }
        if shape_of(what).is_none_or(|w| is.shape() != Some(w)) {
            return Err(MF_E_INVALIDMEDIATYPE.into());
        }
        if how & MFT_SET_TYPE_TEST_ONLY.0 as u32 == 0 {
            (is.to, is.changed, is.room) = (Some(copy(what)?), false, None);
        }
        Ok(())
    }

    fn GetInputCurrentType(&self, stream: u32) -> Result<IMFMediaType> {
        first(stream)?;
        copy(self.is().from.as_ref().ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?)
    }

    fn GetOutputCurrentType(&self, stream: u32) -> Result<IMFMediaType> {
        first(stream)?;
        copy(self.is().to.as_ref().ok_or(MF_E_TRANSFORM_TYPE_NOT_SET)?)
    }

    fn GetInputStatus(&self, stream: u32) -> Result<u32> {
        first(stream)?;
        let is = self.is();
        Ok(if is.changed || is.card.as_ref().is_some_and(Card::has) { 0 } else { MFT_INPUT_STATUS_ACCEPT_DATA.0 as u32 })
    }

    fn GetOutputStatus(&self) -> Result<u32> {
        let is = self.is();
        Ok(if is.changed || is.card.as_ref().is_some_and(Card::has) { MFT_OUTPUT_STATUS_SAMPLE_READY.0 as u32 } else { 0 })
    }

    fn SetOutputBounds(&self, _: i64, _: i64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn ProcessEvent(&self, _: u32, _: Ref<IMFMediaEvent>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn ProcessMessage(&self, what: MFT_MESSAGE_TYPE, with: usize) -> Result<()> {
        let mut is = self.is();
        match what {
            MFT_MESSAGE_SET_D3D_MANAGER => {
                (is.card, is.room) = (None, None);
                let raw = with as *mut core::ffi::c_void;
                // SAFETY: the message gives an object of the caller's, or nothing.
                is.manager = unsafe { IUnknown::from_raw_borrowed(&raw) }.map(Interface::cast).transpose()?;
            }
            MFT_MESSAGE_COMMAND_FLUSH => is.card.iter_mut().for_each(Card::forget),
            MFT_MESSAGE_COMMAND_DRAIN => {
                if let Some(card) = &mut is.card {
                    card.drain();
                    card.ends();
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn ProcessInput(&self, stream: u32, sample: Ref<IMFSample>, _: u32) -> Result<()> {
        first(stream)?;
        let mut is = self.is();
        if is.to.is_none() {
            return Err(MF_E_TRANSFORM_TYPE_NOT_SET.into());
        }
        is.takes(sample.as_ref().ok_or(E_POINTER)?)
    }

    fn ProcessOutput(&self, _: u32, n: u32, to: *mut MFT_OUTPUT_DATA_BUFFER, status: *mut u32) -> Result<()> {
        put(status, 0);
        if n != 1 || to.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let mut is = self.is();
        // SAFETY: one buffer of the caller's, as was checked.
        let to = unsafe { &mut *to };
        to.dwStatus = 0;
        if is.changed {
            to.dwStatus = MFT_OUTPUT_DATA_BUFFER_FORMAT_CHANGE.0 as u32;
            return Err(MF_E_TRANSFORM_STREAM_CHANGE.into());
        }
        let sample = is.hands()?;
        to.pSample = std::mem::ManuallyDrop::new(Some(sample));
        Ok(())
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;

    #[test]
    fn hvcc_extracts_parameter_sets() {
        let mut box_bytes = vec![0u8; 23];
        box_bytes[0] = 1;
        box_bytes[22] = 2; // 2 arrays: SPS (33) and PPS (34)
        // Array 0: 1 NAL of length 4
        box_bytes.extend_from_slice(&[33, 0, 1, 0, 4, 0x42, 0x01, 0xaa, 0xbb]);
        // Array 1: 1 NAL of length 3
        box_bytes.extend_from_slice(&[34, 0, 1, 0, 3, 0x44, 0x01, 0xcc]);
        let got = read::hvcc(&box_bytes);
        assert_eq!(got, vec![&[0x42, 0x01, 0xaa, 0xbb][..], &[0x44, 0x01, 0xcc][..]]);
        assert!(read::hvcc(&[0; 23]).is_empty());
        assert!(read::hvcc(&[1; 10]).is_empty());
    }

    fn begin() -> render::Device {
        // SAFETY: this thread's own.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap();
        }
        render::Device::new().unwrap()
    }

    /// The bytes of a picture as ffmpeg writes them: the brightness, then the colours, without what fills up the rows.
    fn bytes(dev: &ID3D11Device, s: &IMFSample) -> Vec<u8> {
        // SAFETY: a copy of the picture that the processor can read, unmapped again.
        unsafe {
            let on: IMFDXGIBuffer = s.GetBufferByIndex(0).unwrap().cast().unwrap();
            let mut p = std::ptr::null_mut();
            on.GetResource(&ID3D11Texture2D::IID, &mut p).unwrap();
            let from = ID3D11Texture2D::from_raw(p);
            let mut d = D3D11_TEXTURE2D_DESC::default();
            from.GetDesc(&mut d);
            (d.Usage, d.BindFlags, d.CPUAccessFlags, d.MiscFlags, d.ArraySize) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32, 0, 1);
            let mut to = None;
            dev.CreateTexture2D(&d, None, Some(&mut to)).unwrap();
            let (to, ctx) = (to.unwrap(), dev.GetImmediateContext().unwrap());
            ctx.CopySubresourceRegion(&to, 0, 0, 0, 0, &from, on.GetSubresourceIndex().unwrap(), None);
            let mut m = Default::default();
            ctx.Map(&to, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            let wide = d.Width as usize * if d.Format == windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_P010 { 2 } else { 1 };
            let out = (0..d.Height as usize * 3 / 2).flat_map(|y| std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * m.RowPitch as usize), wide).to_vec()).collect();
            ctx.Unmap(&to, 0);
            out
        }
    }

    /// Lists what H.265 decoders Windows registers on this PC.
    #[test]
    #[ignore = "lists what this PC has"]
    fn what_windows_has() {
        begin();
        let hard = MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER;
        let soft = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER;
        for (what, how) in [("of the card", hard), ("of Windows", soft)] {
            println!("{what}: {:?}", listed(how));
        }
    }

    /// The names of those that say they decode H.265.
    fn listed(how: MFT_ENUM_FLAG) -> Vec<String> {
        let what = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_HEVC };
        let (mut all, mut n) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
        // SAFETY: as in `windows_can`.
        unsafe {
            MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER, how, Some(&what), None, &mut all, &mut n).unwrap();
            let out = (0..n as usize)
                .map(|i| {
                    let one = (*all.add(i)).take().unwrap();
                    let mut name = [0; 200];
                    let _ = one.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut name, None);
                    String::from_utf16_lossy(&name).trim_end_matches('\0').to_string()
                })
                .collect();
            windows::Win32::System::Com::CoTaskMemFree(Some(all.cast_const().cast()));
            out
        }
    }

    /// Each picture of made-up films against the one that ffmpeg makes of it: `dev/hevc.sh` makes both.
    #[test]
    #[ignore = "needs the films of dev/hevc.sh"]
    fn pictures_are_as_they_should_be() {
        begin();
        for card in cards() {
            assert!(card::can(&card));
            pictures(card);
        }
    }

    /// Every card of this PC that decodes H.265.
    fn cards() -> Vec<ID3D11Device> {
        use windows::Win32::Graphics::{Direct3D::D3D_DRIVER_TYPE_UNKNOWN, Dxgi::*};
        // SAFETY: plain creation calls, into locals.
        unsafe {
            let all: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            (0..)
                .map_while(|i| all.EnumAdapters1(i).ok())
                .filter_map(|a| {
                    let mut dev = None;
                    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
                    let name = a.GetDesc1().map(|d| String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string());
                    let made = D3D11CreateDevice(&a, D3D_DRIVER_TYPE_UNKNOWN, Default::default(), flags, None, D3D11_SDK_VERSION, Some(&mut dev), None, None);
                    let dev = dev.filter(card::can);
                    println!("{name:?}: made {:?}, decodes {}", made.is_ok(), dev.is_some());
                    dev.inspect(|d| _ = d.cast::<ID3D11Multithread>().unwrap().SetMultithreadProtected(true))
                })
                .collect()
        }
    }

    fn pictures(card: ID3D11Device) {
        let mut films: Vec<_> = std::fs::read_dir("../../target/dev/hevc/films").unwrap().flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "mp4")).collect();
        films.sort();
        assert!(!films.is_empty());
        for path in films {
            let want = std::fs::read(path.with_extension("raw")).unwrap();
            // SAFETY: calls as Media Foundation makes them.
            unsafe {
                let r = MFCreateSourceReaderFromURL(&windows_core::HSTRING::from(path.as_path()), None).unwrap();
                let track = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
                let kind = r.GetNativeMediaType(track, 0).unwrap();
                r.SetCurrentMediaType(track, None, &kind).unwrap();
                let t: IMFTransform = Decoder { is: Mutex::new(Is::new().unwrap()) }.into();
                let keeps = super::super::engine::manager(&card).unwrap();
                t.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, keeps.as_raw() as usize).unwrap();
                t.SetInputType(0, &kind, 0).unwrap();
                t.SetOutputType(0, &t.GetOutputAvailableType(0, 0).unwrap(), 0).unwrap();
                let (mut n, mut off, mut last, mut wrong, mut over) = (0, 0, i64::MIN, Vec::new(), false);
                while !over {
                    let (mut flags, mut sample) = (0, None);
                    r.ReadSample(track, 0, None, Some(&mut flags), None, Some(&mut sample)).unwrap();
                    over = flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0;
                    if over {
                        t.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0).unwrap();
                    }
                    let mut given = sample.is_none();
                    loop {
                        if !given {
                            match t.ProcessInput(0, sample.as_ref().unwrap(), 0) {
                                Ok(()) => given = true,
                                Err(e) => assert_eq!(e.code(), MF_E_NOTACCEPTING),
                            }
                        }
                        let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
                        let mut status = 0;
                        match t.ProcessOutput(0, &mut out, &mut status) {
                            Ok(()) => {
                                let s = std::mem::ManuallyDrop::take(&mut out[0].pSample).unwrap();
                                let at = s.GetSampleTime().unwrap();
                                assert!(at > last, "{path:?}: {at} after {last}");
                                last = at;
                                let got = bytes(&card, &s);
                                if want.get(off..off + got.len()) != Some(&got[..]) {
                                    wrong.push(n);
                                }
                                off += got.len();
                                n += 1;
                            }
                            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => t.SetOutputType(0, &t.GetOutputAvailableType(0, 0).unwrap(), 0).unwrap(),
                            Err(e) => {
                                assert_eq!(e.code(), MF_E_TRANSFORM_NEED_MORE_INPUT);
                                if given {
                                    break;
                                }
                            }
                        }
                    }
                }
                println!("{}: {n} pictures, wrong {wrong:?}, {off} of {} bytes", path.file_stem().unwrap().to_string_lossy(), want.len());
                assert!(wrong.is_empty() && off == want.len());
            }
        }
    }

    /// Windows' own player takes this one, renders real frames through TransferVideoFrame, keeps working after jumps,
    /// survives MFShutdown into a second film, and feeds the preview scrubber.
    #[test]
    #[ignore = "needs the films of dev/hevc.sh"]
    fn the_player_plays_with_it() {
        use super::super::engine::{Ask, Engine, Start, Tell};
        use super::super::preview::Preview;
        let dev = render::Device::new().unwrap();
        // Force our local decoder ahead of Windows' own codec without holding an extra MFStartup here.
        assert!(fallback(dev.card()) || ready(dev.card()));
        let canonical = |p: &str| std::fs::canonicalize(p).unwrap().to_string_lossy().trim_start_matches(r"\\?\").to_string();
        let path = std::env::var("FILM").map(|p| canonical(&p)).unwrap_or_else(|_| canonical("../../target/dev/hevc/films/deep.mp4"));
        let start = Start { path: path.clone(), from: 0.0, plays: true, volume: 0.0, muted: true, rate: 1.0, again: false, silent: true };
        let before = MADE.load(Relaxed);
        let engine = Engine::new(dev.clone(), start, || ());
        let told = engine.tells.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let Tell::Open(facts) = told else { panic!("expected Open") };
        engine.ask(Ask::Size(640, 360));
        let Tell::Film(reel) = engine.tells.recv_timeout(std::time::Duration::from_secs(3)).unwrap() else { panic!("expected Film") };
        let board = render::glass::board::Board::new(&dev, (64, 64), 1.0).unwrap();
        let bmp = board.reel(&reel).unwrap();
        let px = board.fetch_solid(&bmp, (320, 180, 1, 1)).unwrap();
        assert!(px[0] > 0 || px[1] > 0 || px[2] > 0, "rendered frame is black: {px:?}");
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let played = MADE.load(Relaxed) - before;
        let shown = engine.shared.shown.load(Relaxed);
        if std::env::var_os("FILM").is_some() {
            println!("opened; {played} pictures decoded, {shown} shown");
            engine.end();
            return;
        }
        assert!(played > 20 && shown > 10, "played={played} shown={shown}");
        for to in [0.2, 1.5, 0.7] {
            engine.ask(Ask::Seek(to, true));
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        let jumped = MADE.load(Relaxed) - before;
        println!("{played} pictures played ({shown} shown), {jumped} after the jumps");
        assert!(jumped > played);
        engine.end();

        // A second film after the first engine called MFShutdown still uses our decoder and renders frames.
        let path2 = canonical("../../target/dev/hevc/films/drone.mp4");
        let before2 = MADE.load(Relaxed);
        let engine2 = Engine::new(dev.clone(), Start { path: path2, from: 0.0, plays: true, volume: 0.0, muted: true, rate: 1.0, again: false, silent: true }, || ());
        assert!(matches!(engine2.tells.recv_timeout(std::time::Duration::from_secs(5)), Ok(Tell::Open(_))));
        engine2.ask(Ask::Size(640, 360));
        assert!(matches!(engine2.tells.recv_timeout(std::time::Duration::from_secs(3)), Ok(Tell::Film(_))));
        assert!(MADE.load(Relaxed) > before2 && engine2.shared.shown.load(Relaxed) > 0);
        engine2.end();

        // Scrubbing preview also decodes with our local MFT.
        let (tx, rx) = std::sync::mpsc::channel();
        let preview = Preview::new(dev, path, facts.size, move |p| { let _ = tx.send(p); });
        preview.ask(0.5);
        let pic = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("preview frame");
        assert!(pic.bgra.chunks(4).any(|c| c[..3].iter().any(|&v| v > 20)), "preview is black");
    }
}
