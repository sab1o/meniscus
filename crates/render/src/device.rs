//! The graphics device. Loading the driver is the slowest part of a start, so the process has one set of
//! devices, and keeps it until the graphics card goes away.

use crate::glass::Kit;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HMODULE};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionVisual};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
use windows_core::{BOOL, Error, IUnknown, Interface, Result};

/// The set all windows share.
static SHARED: Mutex<Option<Device>> = Mutex::new(None);

struct Set {
    d3d: ID3D11Device,
    now: ID3D11DeviceContext,
    dxgi: IDXGIDevice3,
    chains: IDXGIFactory2,
    d2d: ID2D1Device,
    /// Direct2D's own lock around `now`, which it draws with too.
    lock: ID2D1Multithread,
    kit: Mutex<Option<Arc<Kit>>>,
    lost: AtomicBool,
}

// SAFETY: the Direct3D device and the DXGI factory are free-threaded, the Direct2D factory is of the
// multi-threaded kind, and the one context there is, which the kit is used with too, is only touched under `lock`.
unsafe impl Send for Set {}
// SAFETY: as above.
unsafe impl Sync for Set {}

/// The shared devices, counted: a copy costs nothing.
#[derive(Clone)]
pub struct Device(Arc<Set>);

/// A lock is as good after a panic as before: nothing here is left half done.
fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

/// Has the lock of Direct2D until it is dropped, also when what runs under it panics.
struct Alone<'a>(&'a ID2D1Multithread);

impl<'a> Alone<'a> {
    fn new(lock: &'a ID2D1Multithread) -> Self {
        // SAFETY: left when this is dropped, on the same thread: it is not `Send`.
        unsafe { lock.Enter() };
        Self(lock)
    }
}

impl Drop for Alone<'_> {
    fn drop(&mut self) {
        // SAFETY: entered in `new`.
        unsafe { self.0.Leave() };
    }
}

impl Device {
    /// The set of this process. The first call makes it, and so does the first one after the card went away.
    pub fn new() -> Result<Self> {
        Self::kept_in(&SHARED)
    }

    fn kept_in(slot: &Mutex<Option<Self>>) -> Result<Self> {
        let mut slot = open(slot);
        if let Some(dev) = slot.as_ref().filter(|d| !d.gone()) {
            return Ok(dev.clone());
        }
        // The old one goes before the new one comes.
        *slot = None;
        let dev = Self::make()?;
        *slot = Some(dev.clone());
        Ok(dev)
    }

    fn make() -> Result<Self> {
        let (mut d3d, mut now) = (None, None);
        // Without the driver's own threads, which cost memory all the time and help only who draws a lot.
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
        // SAFETY: plain creation calls; the results go into locals.
        unsafe {
            let mut with = |flags| D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut d3d), None, Some(&mut now));
            // Instant replay films with it too, where the driver can.
            with(flags | D3D11_CREATE_DEVICE_VIDEO_SUPPORT).or_else(|_| with(flags))?;
            let d3d: ID3D11Device = d3d.ok_or_else(Error::empty)?;
            let now: ID3D11DeviceContext = now.ok_or_else(Error::empty)?;
            let _ = now.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice3 = d3d.cast()?;
            // The most there is: a game that keeps the card busy must not make the dock stutter.
            let _ = dxgi.SetGPUThreadPriority(7);
            let chains = dxgi.GetAdapter()?.GetParent()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)?;
            let d2d = factory.CreateDevice(&dxgi)?;
            let lock = factory.cast()?;
            Ok(Self(Arc::new(Set { d3d, now, dxgi, chains, d2d, lock, kit: Mutex::default(), lost: AtomicBool::new(false) })))
        }
    }

    pub fn d3d(&self) -> &ID3D11Device {
        &self.0.d3d
    }

    /// Runs what uses the immediate context or a swap chain, while nobody else does, Direct2D included. All
    /// windows wait for it: nothing in there may wait for anything.
    pub fn with_dxgi<T>(&self, call: impl FnOnce() -> Result<T>) -> Result<T> {
        let result = {
            let _alone = Alone::new(&self.0.lock);
            call()
        };
        self.check(result)
    }

    /// The one kit of this set. A closure that fails leaves nothing behind.
    pub(crate) fn kit(&self, make: impl FnOnce(&Device) -> Result<Kit>) -> Result<Arc<Kit>> {
        let mut kit = open(&self.0.kit);
        if let Some(kit) = &*kit {
            return Ok(kit.clone());
        }
        let new = Arc::new(make(self)?);
        *kit = Some(new.clone());
        Ok(new)
    }

    /// Hands the result on. An error may mean that the card is gone: then this set is given up.
    pub(crate) fn check<T>(&self, result: Result<T>) -> Result<T> {
        if let Err(e) = &result {
            if e.code() == D2DERR_RECREATE_TARGET {
                self.0.lost.store(true, Ordering::Release);
            }
            self.gone();
        }
        result
    }

    /// Asks the device itself, and remembers it.
    fn gone(&self) -> bool {
        // SAFETY: a question any thread may ask.
        if !self.lost() && unsafe { self.0.d3d.GetDeviceRemovedReason() }.is_err() {
            self.0.lost.store(true, Ordering::Release);
        }
        self.lost()
    }

    pub(crate) fn lost(&self) -> bool {
        self.0.lost.load(Ordering::Acquire)
    }

    /// For the thread that asks.
    pub(crate) fn create_context(&self) -> Result<ID2D1DeviceContext> {
        // SAFETY: a plain creation call.
        self.check(unsafe { self.0.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) })
    }

    /// One for each window.
    pub(crate) fn create_composition_device(&self) -> Result<IDCompositionDevice> {
        // SAFETY: a plain creation call.
        self.check(unsafe { DCompositionCreateDevice(&self.0.dxgi) })
    }

    pub(crate) fn create_swap_chain(&self, w: u32, h: u32, buffers: u32) -> Result<SwapChain> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w.max(1),
            Height: h.max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: buffers,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        // SAFETY: the description outlives the call.
        let chain = self.with_dxgi(|| unsafe { self.0.chains.CreateSwapChainForComposition(&self.0.d3d, &desc, None) })?;
        Ok(SwapChain { dev: self.clone(), chain })
    }

    /// Whether Windows draws with the processor, as without a graphics card.
    pub fn soft(&self) -> bool {
        // SAFETY: plain queries.
        unsafe { self.0.dxgi.GetAdapter().and_then(|a| a.GetDesc()) }.is_ok_and(|d| (d.VendorId, d.DeviceId) == (0x1414, 0x8c))
    }

    /// Bytes in use by this process: on the card, and near it.
    pub fn holds(&self) -> (u64, u64) {
        // SAFETY: plain queries.
        let Ok(card) = (unsafe { self.0.dxgi.GetAdapter() }).and_then(|c| c.cast::<IDXGIAdapter3>()) else { return (0, 0) };
        let used = |group| {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            // SAFETY: the result is a local.
            let asked = unsafe { card.QueryVideoMemoryInfo(0, group, &mut info) };
            asked.map_or(0, |()| info.CurrentUsage)
        };
        (used(DXGI_MEMORY_SEGMENT_GROUP_LOCAL), used(DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL))
    }

    /// Waits until all that was uploaded has arrived, but not for ever. A driver keeps as much memory
    /// for good as was ever on its way at once: call it now and then between many pictures. The same goes for all that
    /// was drawn.
    pub fn landed(&self) {
        let desc = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
        let mut mark = None;
        // SAFETY: the description and the result are locals.
        if self.check(unsafe { self.0.d3d.CreateQuery(&desc, Some(&mut mark)) }).is_err() {
            return;
        }
        let Some(mark) = mark else { return };
        // SAFETY: our own query, under the lock.
        let sent = self.with_dxgi(|| unsafe {
            self.0.now.End(&mark);
            self.0.now.Flush();
            Ok(())
        });
        if sent.is_err() {
            return;
        }
        for _ in 0..200 {
            let mut there = BOOL(0);
            // "Not yet" is no error and leaves the answer alone. Not told to spare the flush: then the answer
            // sometimes never comes.
            // SAFETY: the answer is a local of the size given.
            let asked = self.with_dxgi(|| unsafe { self.0.now.GetData(&mark, Some((&raw mut there).cast::<c_void>()), size_of::<BOOL>() as u32, 0) });
            if asked.is_err() || there.as_bool() {
                return;
            }
            std::thread::sleep(Duration::from_micros(200));
        }
    }

    /// Gives back what is only kept to be quick, once nothing moves. The next frame makes it again.
    pub fn trim(&self) {
        // SAFETY: under the lock.
        let _ = self.with_dxgi(|| unsafe {
            self.0.d2d.ClearResources(0);
            self.0.now.Flush();
            self.0.dxgi.Trim();
            Ok(())
        });
        settle();
    }
}

/// The frames of one visual. Only for the thread of its window.
pub(crate) struct SwapChain {
    dev: Device,
    chain: IDXGISwapChain1,
}

impl SwapChain {
    /// For a visual, which keeps it.
    pub(crate) fn content(&self) -> Result<IUnknown> {
        self.chain.cast()
    }

    /// Shows these pixels, as many as it has.
    pub(crate) fn fill(&self, bgra: &[u8]) -> Result<()> {
        self.dev.with_dxgi(|| {
            let buffer = self.buffer()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: under the lock; there is a pixel for each of the buffer's.
            unsafe {
                buffer.GetDesc(&mut d);
                assert_eq!(bgra.len() as u32, d.Width * d.Height * 4);
                self.dev.d3d().GetImmediateContext()?.UpdateSubresource(&buffer, 0, None, bgra.as_ptr().cast(), d.Width * 4, 0);
            }
            Ok(())
        })?;
        self.present()
    }

    /// The caller commits.
    pub(crate) fn attach(&self, visual: &IDCompositionVisual) -> Result<()> {
        // SAFETY: a visual of the same thread.
        self.dev.check(unsafe { visual.SetContent(&self.chain) })
    }

    /// Fails while anybody holds on to a buffer.
    pub(crate) fn resize(&self, w: u32, h: u32) -> Result<()> {
        // SAFETY: under the lock; 0 and "unknown" leave the number and the kind of buffers as they are.
        self.dev.with_dxgi(|| unsafe { self.chain.ResizeBuffers(0, w.max(1), h.max(1), DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)) })
    }

    /// The buffer the next [`Self::present`] shows.
    pub(crate) fn buffer(&self) -> Result<ID3D11Texture2D> {
        // SAFETY: there always is a buffer 0.
        self.dev.with_dxgi(|| unsafe { self.chain.GetBuffer(0) })
    }

    /// Shows the frame at the next refresh. While the queue is full it waits outside the lock, or every other
    /// window would wait with it.
    pub(crate) fn present(&self) -> Result<()> {
        const SHORT: Duration = Duration::from_millis(4);
        let _part = crate::meter::part("present");
        loop {
            let shown = {
                let _alone = Alone::new(&self.dev.0.lock);
                // SAFETY: under the lock. The chain has no window, so no message is sent from here.
                unsafe { self.chain.Present(1, DXGI_PRESENT_DO_NOT_WAIT) }
            };
            if shown != DXGI_ERROR_WAS_STILL_DRAWING {
                return self.dev.check(shown.ok());
            }
            let t = std::time::Instant::now();
            // SAFETY: only waits. With the screen off it may come back at once.
            if unsafe { DwmFlush() }.is_err() || t.elapsed() < Duration::from_micros(200) {
                std::thread::sleep(SHORT);
            }
        }
    }
}

/// Has Windows take back the empty pages of this process's heaps.
pub fn settle() {
    /// `HEAP_OPTIMIZE_RESOURCES_INFORMATION`: its version, and no flags.
    const INFO: [u32; 2] = [1, 0];
    // SAFETY: no heap stands for all of them; the information is of the size and form asked for.
    let _ = unsafe { HeapSetInformation(None, HeapOptimizeResources, Some(INFO.as_ptr().cast()), size_of_val(&INFO)) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::E_FAIL;

    #[test]
    fn all_threads_get_the_same_set() {
        let far = std::thread::spawn(Device::new);
        let near = Device::new().unwrap();
        assert_eq!(near.d3d().as_raw(), far.join().unwrap().unwrap().d3d().as_raw());
        assert!(!near.lost());
        near.landed();
        near.trim();
        // Without a card Windows counts nothing as held.
        assert!(near.soft() || near.holds().0 + near.holds().1 > 0);
    }

    #[test]
    fn a_kit_is_made_once_and_again_after_a_failure() {
        let dev = Device::make().unwrap();
        assert!(dev.kit(|_| Err(E_FAIL.into())).is_err());
        // A board asks for the real one.
        crate::glass::board::Board::new(&dev, (8, 8), 1.0).unwrap();
        let again = || dev.kit(|_| unreachable!("there is one")).unwrap();
        assert!(Arc::ptr_eq(&again(), &again()));
    }

    #[test]
    fn a_lost_set_is_replaced() {
        let slot = Mutex::new(None);
        let dev = Device::kept_in(&slot).unwrap();
        assert_eq!(dev.check::<()>(Err(E_FAIL.into())).unwrap_err().code(), E_FAIL);
        assert!(!dev.lost());
        assert_eq!(Device::kept_in(&slot).unwrap().d3d().as_raw(), dev.d3d().as_raw());
        assert_eq!(dev.check::<()>(Err(D2DERR_RECREATE_TARGET.into())).unwrap_err().code(), D2DERR_RECREATE_TARGET);
        assert!(dev.lost());
        let new = Device::kept_in(&slot).unwrap();
        assert!(!new.lost() && new.d3d().as_raw() != dev.d3d().as_raw());
    }

    #[test]
    fn a_chain_is_never_empty_and_grows() {
        let chain = Device::make().unwrap().create_swap_chain(0, 0, 2).unwrap();
        let size = || {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: the result is a local.
            unsafe { chain.buffer().unwrap().GetDesc(&mut desc) };
            (desc.Width, desc.Height)
        };
        assert_eq!(size(), (1, 1));
        chain.resize(30, 20).unwrap();
        assert_eq!(size(), (30, 20));
    }

    #[test]
    fn a_panic_leaves_the_lock() {
        let dev = Device::make().unwrap();
        let other = dev.clone();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dev.with_dxgi::<()>(|| panic!("on purpose")))).is_err());
        std::thread::spawn(move || other.with_dxgi(|| Ok(()))).join().unwrap().unwrap();
    }
}
