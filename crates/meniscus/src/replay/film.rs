//! The main screen as a film: Windows hands over its picture when something on it changed, and the graphics card
//! makes the film of it. The processor never sees a picture, and where nothing moves nothing is done.

use super::Msg;
use super::Reel;
use std::sync::mpsc::Sender;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{E_FAIL, HMODULE, POINT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIDevice, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows_core::{Error, Interface, Result, factory};

/// A film can begin only at a whole picture: there is one this often, in Windows' 100 ns.
pub(super) const WHOLE: i64 = 20_000_000;
/// A picture may come so much before its beat.
const EARLY: i64 = 32_000;
/// How many pictures of the screen Windows has room for. One: each is turned into one of the film and given back as
/// it comes, whether the card can take that yet or not. A second one is 8 MB on the card.
const POOL: i32 = 1;

/// How the film is made.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct How {
    pub rate: u32,
    /// Lines of the picture at most; a larger screen is made smaller.
    pub lines: u32,
    /// Bits a second while much moves.
    pub bits: u32,
    /// HEVC: the same picture in fewer bits, which not every player and chat shows.
    pub small: bool,
}

impl How {
    /// The size of the film of a screen: even numbers, as the format wants them.
    pub fn size(&self, screen: (u32, u32)) -> (u32, u32) {
        let lines = self.lines.min(screen.1).max(2);
        let wide = (u64::from(screen.0) * u64::from(lines) / u64::from(screen.1.max(1))) as u32;
        (wide.max(2) & !1, lines & !1)
    }
}

fn gone() -> Error {
    Error::from_hresult(E_FAIL)
}

fn card_of(screen: HMONITOR) -> Result<IDXGIAdapter> {
    // SAFETY: plain queries.
    unsafe {
        let all: IDXGIFactory1 = CreateDXGIFactory1()?;
        for i in 0.. {
            let card = all.EnumAdapters(i)?;
            for n in 0.. {
                let Ok(output) = card.EnumOutputs(n) else { break };
                if output.GetDesc()?.Monitor == screen {
                    return Ok(card);
                }
            }
        }
        Err(gone())
    }
}

/// Makes NV12 of the size of the film from pictures of the screen, on the card.
struct Turn {
    dev: ID3D11VideoDevice,
    ctx: ID3D11VideoContext1,
    kinds: ID3D11VideoProcessorEnumerator,
    turns: ID3D11VideoProcessor,
}

impl Turn {
    fn new(dev: &ID3D11Device, from: (u32, u32), to: (u32, u32), rate: u32) -> Result<Self> {
        let rate = DXGI_RATIONAL { Numerator: rate, Denominator: 1 };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC { InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, InputFrameRate: rate, InputWidth: from.0, InputHeight: from.1, OutputFrameRate: rate, OutputWidth: to.0, OutputHeight: to.1, Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED };
        // SAFETY: descriptions outlive the calls.
        unsafe {
            let ctx: ID3D11VideoContext1 = dev.GetImmediateContext()?.cast()?;
            let dev: ID3D11VideoDevice = dev.cast()?;
            let kinds = dev.CreateVideoProcessorEnumerator(&desc)?;
            let turns = dev.CreateVideoProcessor(&kinds, 0)?;
            ctx.VideoProcessorSetStreamColorSpace1(&turns, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            ctx.VideoProcessorSetOutputColorSpace1(&turns, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            // The driver would "improve" the picture by its own taste.
            ctx.VideoProcessorSetStreamAutoProcessingMode(&turns, 0, false);
            Ok(Self { dev, ctx, kinds, turns })
        }
    }

    fn turn(&self, from: &ID3D11Texture2D, to: &ID3D11Texture2D, layer: u32) -> Result<()> {
        let out = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY, Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2DArray: D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: layer, ArraySize: 1 } } };
        let input = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } } };
        // SAFETY: views of textures that live through the call; the stream's view is released after it.
        unsafe {
            let (mut a, mut b) = (None, None);
            self.dev.CreateVideoProcessorOutputView(to, &self.kinds, &out, Some(&mut a))?;
            self.dev.CreateVideoProcessorInputView(from, &self.kinds, &input, Some(&mut b))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: std::mem::ManuallyDrop::new(b), ..Default::default() };
            let done = self.ctx.VideoProcessorBlt(&self.turns, a.as_ref().ok_or_else(gone)?, 0, std::slice::from_ref(&stream));
            std::mem::ManuallyDrop::drop(&mut stream.pInputSurface);
            done
        }
    }
}

/// What the card says while it writes.
struct Events(IMFMediaEventGenerator);

// SAFETY: made to be asked from any thread.
unsafe impl Send for Events {}

impl Events {
    /// Waits for the next one. None: it writes no more.
    fn next(&self) -> Option<IMFMediaEvent> {
        // SAFETY: a plain call.
        unsafe { self.0.GetEvent(MF_EVENT_FLAG_NONE) }.ok()
    }
}

/// A picture of the screen, given back to Windows whatever happens.
struct Taken(Direct3D11CaptureFrame);

impl Drop for Taken {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}

/// The screen being filmed.
pub struct Film {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    screen: SizeInt32,
    turn: Turn,
    writer: IMFTransform,
    asks: ICodecAPI,
    room: IMFVideoSampleAllocatorEx,
    how: How,
    /// The card can take so many pictures now.
    wants: u32,
    /// The newest picture of the film, not given to it yet, and when it was on the screen.
    next: Option<(IMFSample, i64)>,
    last: i64,
    whole: i64,
    _keeps: IMFDXGIDeviceManager,
}

fn pair(a: u32, b: u32) -> u64 {
    u64::from(a) << 32 | u64::from(b)
}

fn kind(format: &windows_core::GUID, size: (u32, u32), rate: u32) -> Result<IMFMediaType> {
    // SAFETY: plain numbers written into an object of our own.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, format)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(size.0, size.1))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(rate, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

/// What writes the film on that card. None on it is an error: the processor would be busy all day with it.
fn writer(card: &IDXGIAdapter, format: windows_core::GUID) -> Result<IMFTransform> {
    let takes = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
    let gives = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: format };
    // SAFETY: the list is Windows' own, freed here; what stands in it is released one by one.
    unsafe {
        let luid = card.GetDesc()?.AdapterLuid;
        let mut on = None;
        MFCreateAttributes(&mut on, 1)?;
        let on = on.ok_or_else(gone)?;
        on.SetBlob(&MFT_ENUM_ADAPTER_LUID, std::slice::from_raw_parts((&raw const luid).cast(), size_of_val(&luid)))?;
        let (mut all, mut n) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
        MFTEnum2(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, Some(&takes), Some(&gives), &on, &mut all, &mut n)?;
        let mut first = None;
        for i in 0..n as usize {
            let one = (*all.add(i)).take();
            if first.is_none() {
                first = one.and_then(|a| a.ActivateObject::<IMFTransform>().ok());
            }
        }
        CoTaskMemFree(Some(all.cast()));
        first.ok_or_else(gone)
    }
}

impl Film {
    pub fn begin(how: How, to: &Sender<Msg>) -> Result<Self> {
        // SAFETY: objects of our own; descriptions outlive the calls.
        unsafe {
            let screen = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let card = card_of(screen)?;
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(&card, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let dev = dev.ok_or_else(gone)?;
            // What writes the film uses it from threads of its own.
            let _ = ctx.ok_or_else(gone)?.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(screen)?;
            let size = item.Size()?;
            let from = (size.Width as u32, size.Height as u32);
            let out = how.size(from);
            let turn = Turn::new(&dev, from, out, how.rate)?;

            let (mut token, mut keeps) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut keeps)?;
            let keeps = keeps.ok_or_else(gone)?;
            keeps.ResetDevice(&dev, token)?;

            let (writer, format) = match how.small.then(|| writer(&card, MFVideoFormat_HEVC)) {
                Some(Ok(w)) => (w, MFVideoFormat_HEVC),
                _ => (writer(&card, MFVideoFormat_H264)?, MFVideoFormat_H264),
            };
            writer.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            writer.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, keeps.as_raw() as usize)?;
            let gives = kind(&format, out, how.rate)?;
            let bits = how.bits;
            gives.SetUINT32(&MF_MT_AVG_BITRATE, bits)?;
            gives.SetUINT32(&MF_MT_MPEG2_PROFILE, if format == MFVideoFormat_H264 { eAVEncH264VProfile_High.0 } else { eAVEncH265VProfile_Main_420_8.0 } as u32)?;
            let asks: ICodecAPI = writer.cast()?;
            // What a card does not know it leaves as it is.
            let set = |what, v: u32| drop(asks.SetValue(what, &VARIANT::from(v)));
            // A still screen takes hardly any room, a wild one no more than half as much again.
            set(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32);
            set(&CODECAPI_AVEncCommonMeanBitRate, bits);
            set(&CODECAPI_AVEncCommonMaxBitRate, bits / 2 * 3);
            set(&CODECAPI_AVEncMPVGOPSize, how.rate * 2);
            set(&CODECAPI_AVEncMPVDefaultBPictureCount, 0);
            // As little of the card as it goes: on an RTX 5070 these two are 6 % of what writes films instead of 10 %.
            set(&CODECAPI_AVEncCommonQualityVsSpeed, 0);
            let _ = asks.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
            writer.SetOutputType(0, &gives, 0)?;
            let takes = kind(&MFVideoFormat_NV12, out, how.rate)?;
            writer.SetInputType(0, &takes, 0)?;

            let mut room = None::<IMFVideoSampleAllocatorEx>;
            MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, (&raw mut room).cast())?;
            let room = room.ok_or_else(gone)?;
            room.SetDirectXManager(&keeps)?;
            let mut is = None;
            MFCreateAttributes(&mut is, 1)?;
            let is = is.ok_or_else(gone)?;
            is.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0) as u32)?;
            // Grow the NV12 pool on demand, keeping its full capacity for busy scenes.
            room.InitializeSampleAllocatorEx(1, 12, &is, &takes)?;

            let events = Events(writer.cast()?);
            writer.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            writer.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            let tell = to.clone();
            let _ = std::thread::Builder::new().name("film".into()).spawn(move || {
                while let Some(e) = events.next() {
                    let what = e.GetType().unwrap_or_default();
                    let what = if what == METransformNeedInput.0 as u32 {
                        Msg::Wants
                    } else if what == METransformHaveOutput.0 as u32 {
                        Msg::Has
                    } else {
                        continue;
                    };
                    if tell.send(what).is_err() {
                        break;
                    }
                }
            });

            let seen: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dev.cast::<IDXGIDevice>()?)?.cast()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&seen, DirectXPixelFormat::B8G8R8A8UIntNormalized, POOL, size)?;
            let tell = std::sync::Mutex::new(to.clone());
            pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
                if let Ok(t) = tell.lock() {
                    let _ = t.send(Msg::Frame);
                }
                Ok(())
            }))?;
            let session = pool.CreateCaptureSession(&item)?;
            // No yellow frame around the screen, and each change as it comes, of which `give` picks: older Windows knows neither.
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 10_000 });
            session.StartCapture()?;
            Ok(Self { pool, session, screen: size, turn, writer, asks, room, how, wants: 0, next: None, last: 0, whole: 0, _keeps: keeps })
        }
    }

    /// The card can take one more.
    pub fn wants(&mut self) -> Result<()> {
        self.wants += 1;
        self.give()
    }

    /// The screen changed.
    pub fn frame(&mut self) -> Result<()> {
        let mut newest = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            newest = Some(Taken(f));
        }
        if let Some(f) = newest {
            self.take(&f.0)?;
        }
        self.give()
    }

    fn beat(&self) -> i64 {
        10_000_000 / i64::from(self.how.rate)
    }

    /// Turns a picture of the screen into one of the film, in the place of one the card did not take yet.
    fn take(&mut self, frame: &Direct3D11CaptureFrame) -> Result<()> {
        let at = frame.SystemRelativeTime()?.Duration;
        // One for each beat of the film, the first that is not much too early for it: at 165 changes a second as even
        // as can be, and never more than was asked for.
        if at < self.last + self.beat() - EARLY {
            return Ok(());
        }
        if frame.ContentSize()? != self.screen {
            // Another resolution: a film of another size.
            return Err(gone());
        }
        // SAFETY: textures of our own device; a sample that waits here was given to nobody yet.
        unsafe {
            let from: ID3D11Texture2D = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let sample = match self.next.take() {
                Some((waits, _)) => waits,
                None => self.room.AllocateSample()?,
            };
            let held: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut to = None::<ID3D11Texture2D>;
            held.GetResource(&ID3D11Texture2D::IID, (&raw mut to).cast())?;
            self.turn.turn(&from, to.as_ref().ok_or_else(gone)?, held.GetSubresourceIndex()?)?;
            self.next = Some((sample, at));
        }
        Ok(())
    }

    fn give(&mut self) -> Result<()> {
        if self.wants == 0 {
            return Ok(());
        }
        let Some((sample, at)) = self.next.take() else { return Ok(()) };
        // After a pause a new beat begins.
        let beat = self.beat();
        let at = if at > self.last + 2 * beat { at } else { self.last + beat };
        // SAFETY: a finished sample, which is given away.
        unsafe {
            sample.SetSampleTime(at)?;
            sample.SetSampleDuration(beat)?;
            if at - self.whole >= WHOLE {
                self.whole = at;
                let _ = self.asks.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
            }
            self.writer.ProcessInput(0, &sample, 0)?;
        }
        self.last = at;
        self.wants -= 1;
        Ok(())
    }

    /// The next picture of the film, which the card said it has.
    pub(super) fn has(&mut self, reel: &mut Reel, from: i64) -> Result<()> {
        // SAFETY: the sample and the events are the card's, and released here.
        unsafe {
            let info = self.writer.GetOutputStreamInfo(0)?;
            let own = info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 == 0;
            let sample = if own {
                let s = MFCreateSample()?;
                s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(1 << 20))?)?;
                Some(s)
            } else {
                None
            };
            let (mut out, mut how) = ([MFT_OUTPUT_DATA_BUFFER { pSample: std::mem::ManuallyDrop::new(sample), ..Default::default() }], 0);
            let got = self.writer.ProcessOutput(0, &mut out, &mut how);
            let [mut one] = out;
            std::mem::ManuallyDrop::drop(&mut one.pEvents);
            let sample = std::mem::ManuallyDrop::take(&mut one.pSample);
            match got {
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    self.writer.SetOutputType(0, &self.writer.GetOutputAvailableType(0, 0)?, 0)?;
                    return Ok(());
                }
                other => other?,
            }
            let Some(sample) = sample else { return Ok(()) };
            let at = sample.GetSampleTime()?;
            let whole = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
            let held = sample.ConvertToContiguousBuffer()?;
            let (mut px, mut len) = (std::ptr::null_mut(), 0);
            held.Lock(&mut px, None, Some(&mut len))?;
            reel.add(at, whole, std::slice::from_raw_parts(px, len as usize), from);
            held.Unlock()?;
            Ok(())
        }
    }

    /// What the film is, for the file it goes into.
    pub fn kind(&self) -> Result<IMFMediaType> {
        // SAFETY: a plain query.
        unsafe { self.writer.GetOutputCurrentType(0) }
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        // SAFETY: the end of what was begun; its events end with it, and so the thread that hears them.
        unsafe {
            let _ = self.writer.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.writer.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(end) = self.writer.cast::<IMFShutdown>() {
                let _ = end.Shutdown();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What filming holds on the card, and whether a picture is missed. With `dev/filmed.sh` also while all of the
    /// processor is busy. MENISCUS_CLASS: the priority of the process.
    #[test]
    #[ignore = "films the screen for some seconds and keeps nothing of it"]
    fn what_a_film_holds() {
        use std::time::{Duration, Instant};
        use windows::Win32::Foundation::{COLORREF, RECT};
        use windows::Win32::Graphics::{Dwm::DwmFlush, Gdi::*};
        use windows::Win32::System::{Com::*, Threading::*};
        use windows::Win32::UI::WindowsAndMessaging::*;
        // SAFETY: about this process and thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE).unwrap();
            if let Ok(c) = std::env::var("MENISCUS_CLASS") {
                SetPriorityClass(GetCurrentProcess(), PROCESS_CREATION_FLAGS(c.parse().unwrap())).unwrap();
            }
        }
        // Something small moves with every picture of the screen.
        // SAFETY: a window of that thread.
        std::thread::spawn(|| unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, windows_core::w!("STATIC"), None, WS_POPUP, 40, 40, 120, 120, None, None, None, None).unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            for i in 0u32.. {
                let (dc, b) = (GetDC(Some(h)), CreateSolidBrush(COLORREF(i.wrapping_mul(0x050301) & 0xffffff)));
                FillRect(dc, &RECT { left: 0, top: 0, right: 120, bottom: 120 }, b);
                let _ = DeleteObject(b.into());
                ReleaseDC(Some(h), dc);
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                let _ = DwmFlush();
            }
        });
        let (to, from) = std::sync::mpsc::channel();
        // MENISCUS_HOW: another rate and other lines, as 120x720, with an h behind it for HEVC.
        let how = std::env::var("MENISCUS_HOW").unwrap_or("60x1080".into());
        let (rate, lines) = how.trim_end_matches('h').split_once('x').unwrap();
        let mut film = Film::begin(How { rate: rate.parse().unwrap(), lines: lines.parse().unwrap(), bits: 12_000_000, small: how.ends_with('h') }, &to).unwrap();
        let mut reel = Reel::default();
        let (mut came, mut waited, mut longest) = (0, 0, 0);
        for round in 1..=3 {
            let (until, mut n) = (Instant::now() + Duration::from_secs(2), 0);
            while let Ok(m) = from.recv_timeout(until.saturating_duration_since(Instant::now())) {
                let last = film.last;
                match m {
                    Msg::Frame => (came, waited) = (came + 1, waited + u32::from(film.wants == 0)),
                    Msg::Has => n += 1,
                    _ => {}
                }
                match m {
                    Msg::Frame => film.frame().unwrap(),
                    Msg::Wants => film.wants().unwrap(),
                    Msg::Has => film.has(&mut reel, i64::MAX).unwrap(),
                    _ => {}
                }
                if film.last != last && last != 0 {
                    longest = longest.max((film.last - last) / 10_000);
                }
            }
            println!("{} s: {n} pictures more; {came} changes seen, {waited} while the card could take none, longest gap {longest} ms", round * 2);
        }
    }

    #[test]
    fn a_film_is_no_larger_than_asked_and_even() {
        let how = How { rate: 60, lines: 1080, bits: 12_000_000, small: false };
        assert_eq!(how.size((1920, 1080)), (1920, 1080));
        assert_eq!(how.size((3840, 2160)), (1920, 1080));
        assert_eq!(how.size((3440, 1440)), (2580, 1080));
        assert_eq!(how.size((1367, 769)), (1366, 768));
    }
}
