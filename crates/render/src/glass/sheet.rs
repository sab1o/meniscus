//! A pane of glass in a window of its own, and the thread that draws every pane of the process.
//!
//! The window never takes a click: the surface keeps its own window under the pane for the pointer
//! and the keyboard. The thread sleeps in `GetMessage` while nothing moves.

use super::geometry::{Point, Rect, point};
use super::gpu::{Canvas, Frame, Gpu, Picture, Shown};
use super::morph::{Drops, Layer, Morph};
use super::recipe::Recipe;
use super::spring::{LENGTH, Spring};
use super::OVERSHOOT;
use crate::Device;
use crate::device::{SwapChain, trace};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{Error, Result, w};

const WAKE: u32 = WM_APP + 1;
/// After a stall the motion goes on from where it was.
const MAX_STEP: f32 = 0.034;
/// Frames the resting button stays up after its surface was told to draw its own again.
const HANDOVER: u8 = 3;
/// Frames a closing pane keeps itself on top: the window that opened it comes to the front again,
/// and a topmost one, such as the taskbar, would cover the pane.
const HOLD: u32 = 24;

/// What a pane shows and where it comes from. Boxes are in screen pixels.
pub struct Opening {
    /// The control it pours out of, or a very small box where the pointer is.
    pub from: Rect,
    pub goal: Rect,
    /// Pixels per DIP.
    pub scale: f32,
    /// The sheet's corner radius, in DIPs.
    pub corner: f32,
    pub dark: bool,
    pub behind: Picture,
    /// As large as the goal, with the surface's own box `inset` DIPs inside it.
    pub contents: Canvas,
    /// Between the goal's edge and the box the highlight is measured in, in DIPs.
    pub inset: f32,
    /// The face of the control. Without one the pane fades away as it closes.
    pub button: Option<Canvas>,
    /// Shown at once: the user asked for less motion.
    pub still: bool,
    /// Told when the pane has turned back into its control: a window and a message for it.
    pub closed: Option<(isize, u32)>,
}

impl Opening {
    /// Everything the pane can touch on its way, shadow included: the place to take a picture of.
    pub fn room(from: Rect, goal: Rect, scale: f32) -> RECT {
        let sheet = Recipe::regular(1000.0, true).reach();
        let r = goal.grown(sheet * scale).union(&from.union(&goal).grown(OVERSHOOT * scale));
        RECT { left: r.x.floor() as i32, top: r.y.floor() as i32, right: r.right().ceil() as i32, bottom: r.bottom().ceil() as i32 }
    }
}

/// The highlight under one row, in the contents' DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub rect: Rect,
    pub radius: f32,
    /// How strong it is, 0 to 1.
    pub strength: f32,
}

enum Order {
    New(u32, Arc<AtomicBool>),
    Open(u32, Box<Opening>),
    Contents(u32, Canvas),
    Place(u32, Rect, Canvas),
    Glow(u32, Option<Glow>),
    Close(u32),
    Drop(u32),
}

struct Link {
    orders: Mutex<Sender<Order>>,
    thread: u32,
    broken: AtomicBool,
}

static LINK: Mutex<Option<Arc<Link>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

/// The thread, started when the first pane is made. A lost device ends it; the next pane starts
/// another one.
fn link(dev: &Device) -> Result<Arc<Link>> {
    let mut cell = LINK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(link) = cell.as_ref().filter(|l| !l.broken.load(Ordering::Acquire)) {
        return Ok(link.clone());
    }
    let (orders, received) = channel();
    let (ready, started) = channel();
    let dev = dev.clone();
    std::thread::Builder::new()
        .name("glass".into())
        .spawn(move || {
            // SAFETY: makes this thread's message queue before anyone posts to it.
            let thread = unsafe {
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                GetCurrentThreadId()
            };
            match Gpu::new(&dev) {
                Ok(gpu) => {
                    let _ = ready.send(Ok(thread));
                    Stage { gpu, panes: Vec::new() }.run(received);
                }
                Err(e) => {
                    let _ = ready.send(Err(e));
                }
            }
        })
        .map_err(|_| Error::empty())?;
    let thread = started.recv().map_err(|_| Error::empty())??;
    let link = Arc::new(Link { orders: Mutex::new(orders), thread, broken: AtomicBool::new(false) });
    *cell = Some(link.clone());
    Ok(link)
}

/// Whether this computer can draw the glass. Starts its thread.
pub fn available(dev: &Device) -> bool {
    link(dev).is_ok()
}

/// One pane, driven by the thread of the surface that shows it.
pub struct Sheet {
    id: u32,
    link: Arc<Link>,
    shown: Arc<AtomicBool>,
}

impl Sheet {
    pub fn new(dev: &Device) -> Result<Self> {
        let link = link(dev)?;
        let sheet = Self { id: NEXT.fetch_add(1, Ordering::Relaxed), link, shown: Arc::default() };
        sheet.send(Order::New(sheet.id, sheet.shown.clone()));
        Ok(sheet)
    }

    fn send(&self, order: Order) {
        let sent = self.link.orders.lock().unwrap_or_else(|e| e.into_inner()).send(order).is_ok();
        // SAFETY: a plain message to our own thread's queue.
        if !sent || unsafe { PostThreadMessageW(self.link.thread, WAKE, WPARAM(0), LPARAM(0)) }.is_err() {
            self.link.broken.store(true, Ordering::Release);
        }
    }

    /// Its thread ended with the graphics device: make another sheet.
    pub fn broken(&self) -> bool {
        self.link.broken.load(Ordering::Acquire)
    }

    pub fn open(&self, opening: Opening) {
        self.shown.store(true, Ordering::Release);
        self.send(Order::Open(self.id, Box::new(opening)));
    }

    /// New contents of the same size.
    pub fn contents(&self, contents: Canvas) {
        self.send(Order::Contents(self.id, contents));
    }

    /// New contents in another place or size: the glass flows there.
    pub fn place(&self, goal: Rect, contents: Canvas) {
        self.send(Order::Place(self.id, goal, contents));
    }

    pub fn glow(&self, glow: Option<Glow>) {
        self.send(Order::Glow(self.id, glow));
    }

    /// Draws the pane back into its control, or away.
    pub fn close(&self) {
        self.send(Order::Close(self.id));
    }

}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.send(Order::Drop(self.id));
    }
}

struct Window {
    hwnd: HWND,
    dcomp: IDCompositionDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
}

impl Window {
    fn new(dev: &Device) -> Result<Self> {
        const CLASS: windows_core::PCWSTR = w!("meniscus.glass");
        // SAFETY: a class and a window of this thread, and DirectComposition calls on that window.
        unsafe {
            let inst = GetModuleHandleW(None)?;
            // A second registration fails harmlessly.
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc_), hInstance: inst.into(), lpszClassName: CLASS, ..Default::default() });
            // Layered and transparent together: every click goes to what is under it.
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
            let hwnd = CreateWindowExW(ex, CLASS, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None)?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            let dcomp = dev.create_composition_device()?;
            let target = dev.check(dcomp.CreateTargetForHwnd(hwnd, true))?;
            let visual = dev.check(dcomp.CreateVisual())?;
            dev.check(target.SetRoot(&visual))?;
            Ok(Self { hwnd, dcomp, _target: target, visual })
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: this thread's window.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: default handling.
    unsafe { DefWindowProcW(h, msg, wp, lp) }
}

/// A pane on the screen.
struct Scene {
    swap: SwapChain,
    /// The window: left, top, width, height in screen pixels.
    area: (i32, i32, u32, u32),
    /// The morph's origin in screen pixels. It stays when the window grows.
    zero: (f32, f32),
    from: Rect,
    goal: Rect,
    opening: Opening,
    morph: Morph,
    /// The motion is over: the shape is the goal itself, on whole pixels.
    rest: bool,
    closing: bool,
    /// Frames left before the window goes, once it has turned back into its control.
    leaving: Option<u8>,
    /// The highlight: x, y, width, height, and how visible it is.
    glow: ([Spring; 4], Spring),
    lit: Option<Glow>,
    /// The last highlight's radius, kept while it fades.
    radius: f32,
    gliding: bool,
    dirty: bool,
    last: Instant,
    /// For the trace: frames of this motion, its start and its longest gap.
    motion: (u32, Instant, f32),
}

struct Pane {
    id: u32,
    window: Window,
    shown: Arc<AtomicBool>,
    scene: Option<Scene>,
}

struct Stage {
    gpu: Gpu,
    panes: Vec<Pane>,
}

impl Stage {
    fn run(mut self, orders: Receiver<Order>) {
        let mut msg = MSG::default();
        loop {
            // SAFETY: this thread's message loop.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            while let Ok(order) = orders.try_recv() {
                if let Err(e) = self.obey(order) {
                    trace(&format!("glass: {e}"));
                    if self.gpu.dev.lost() {
                        return self.end();
                    }
                }
            }
            let moving = self.panes.iter().any(|p| p.scene.as_ref().is_some_and(Scene::moving));
            if !moving {
                // SAFETY: sleeps until an order or a window message comes.
                unsafe {
                    if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                        return self.end();
                    }
                    DispatchMessageW(&msg);
                }
                continue;
            }
            // One frame per refresh. Waiting here and not in Present leaves the device's lock
            // to the other surfaces.
            // SAFETY: waits for the compositor.
            if unsafe { DwmFlush() }.is_err() {
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            for i in 0..self.panes.len() {
                if let Err(e) = self.frame(i) {
                    trace(&format!("glass: {e}"));
                    self.hide(i);
                    if self.gpu.dev.lost() {
                        return self.end();
                    }
                }
            }
        }
    }

    fn end(self) {
        for pane in &self.panes {
            pane.shown.store(false, Ordering::Release);
        }
        let mut cell = LINK.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a plain query.
        let me = unsafe { GetCurrentThreadId() };
        if cell.as_ref().is_some_and(|l| l.thread == me)
            && let Some(link) = cell.take()
        {
            link.broken.store(true, Ordering::Release);
        }
    }

    fn at(&self, id: u32) -> Option<usize> {
        self.panes.iter().position(|p| p.id == id)
    }

    fn obey(&mut self, order: Order) -> Result<()> {
        match order {
            Order::New(id, shown) => self.panes.push(Pane { id, window: Window::new(&self.gpu.dev)?, shown, scene: None }),
            Order::Open(id, opening) => {
                if let Some(i) = self.at(id) {
                    self.open(i, *opening)?;
                }
            }
            Order::Contents(id, contents) => {
                if let Some(s) = self.at(id).and_then(|i| self.panes[i].scene.as_mut()) {
                    s.opening.contents = contents;
                    s.dirty = true;
                }
            }
            Order::Place(id, goal, contents) => {
                if let Some(i) = self.at(id) {
                    self.place(i, goal, contents)?;
                }
            }
            Order::Glow(id, glow) => {
                if let Some(s) = self.at(id).and_then(|i| self.panes[i].scene.as_mut()) {
                    s.light(glow);
                }
            }
            Order::Close(id) => {
                if let Some(i) = self.at(id) {
                    match &mut self.panes[i].scene {
                        Some(s) if !s.opening.still => s.close(),
                        _ => self.hide(i),
                    }
                }
            }
            Order::Drop(id) => {
                if let Some(i) = self.at(id) {
                    self.hide(i);
                    self.panes.remove(i);
                }
            }
        }
        Ok(())
    }

    fn open(&mut self, i: usize, opening: Opening) -> Result<()> {
        self.hide(i);
        let t = Instant::now();
        let r = Opening::room(opening.from, opening.goal, opening.scale);
        let area = (r.left, r.top, (r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32);
        let swap = self.gpu.dev.create_swap_chain(area.2, area.3, 2)?;
        let zero = (area.0 as f32, area.1 as f32);
        let to_dips = |r: Rect| dips(r, zero, opening.scale);
        let (from, goal) = (to_dips(opening.from), to_dips(opening.goal));
        let hang = goal.center().y >= from.center().y;
        let still = opening.still;
        let scene = Scene {
            swap,
            area,
            zero,
            from,
            goal,
            morph: Morph::new(from, goal, opening.corner, hang, true),
            rest: still,
            closing: false,
            leaving: None,
            glow: Default::default(),
            lit: None,
            radius: 0.0,
            gliding: false,
            dirty: true,
            last: t,
            motion: (0, t, 0.0),
            opening,
        };
        let pane = &mut self.panes[i];
        pane.shown.store(true, Ordering::Release);
        pane.scene = Some(scene);
        self.frame(i)?;
        let pane = &self.panes[i];
        let window = &pane.window;
        if let Some(s) = &pane.scene {
            s.swap.attach(&window.visual)?;
            // SAFETY: commits our visual and shows our own window, never activated.
            unsafe {
                self.gpu.dev.check(window.dcomp.Commit())?;
                let (x, y, w, h) = s.area;
                SetWindowPos(window.hwnd, Some(HWND_TOPMOST), x, y, w as i32, h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW)?;
            }
        }
        trace(&format!("glass: pane {} opened in {:.1} ms", self.panes[i].id, t.elapsed().as_secs_f64() * 1000.0));
        Ok(())
    }

    fn place(&mut self, i: usize, goal: Rect, contents: Canvas) -> Result<()> {
        let pane = &mut self.panes[i];
        let window = &pane.window;
        let Some(s) = &mut pane.scene else { return Ok(()) };
        if s.closing {
            return Ok(());
        }
        s.opening.contents = contents;
        s.opening.goal = goal;
        s.goal = dips(goal, s.zero, s.opening.scale);
        s.dirty = true;
        let r = Opening::room(s.opening.from, goal, s.opening.scale);
        let (left, top) = (r.left.min(s.area.0), r.top.min(s.area.1));
        let right = r.right.max(s.area.0 + s.area.2 as i32);
        let bottom = r.bottom.max(s.area.1 + s.area.3 as i32);
        let area = (left, top, (right - left) as u32, (bottom - top) as u32);
        if area != s.area {
            if (area.2, area.3) != (s.area.2, s.area.3) {
                s.swap.resize(area.2, area.3)?;
            }
            s.area = area;
            // SAFETY: moves our own window.
            unsafe { SetWindowPos(window.hwnd, None, area.0, area.1, area.2 as i32, area.3 as i32, SWP_NOACTIVATE | SWP_NOZORDER)? };
        }
        let hang = s.goal.center().y >= s.from.center().y;
        s.morph.place(s.from, s.goal, hang);
        if !s.opening.still {
            s.wake();
        }
        Ok(())
    }

    /// One step of the motion, and the picture of it.
    fn frame(&mut self, i: usize) -> Result<()> {
        let pane = &mut self.panes[i];
        let Some(s) = &mut pane.scene else { return Ok(()) };
        if !s.moving() {
            return Ok(());
        }
        if let Some(left) = &mut s.leaving {
            *left -= 1;
            if *left == 0 {
                self.hide(i);
            }
            return Ok(());
        }
        let was_moving = !s.rest;
        s.step();
        let Some((frame, faces)) = s.picture() else {
            if let Some((hwnd, msg)) = s.opening.closed {
                // SAFETY: a posted message; a window that is gone refuses it.
                let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), msg, WPARAM(0), LPARAM(0)) };
            }
            self.hide(i);
            return Ok(());
        };
        let faces = faces.map(|f| f.cloned());
        if s.closing && s.motion.0 < HOLD {
            // SAFETY: our own window, neither moved nor activated.
            let _ = unsafe { SetWindowPos(pane.window.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        let target = s.swap.buffer()?;
        self.gpu.draw(&target, (s.area.2, s.area.3), &frame, [faces[0].as_ref(), faces[1].as_ref(), faces[2].as_ref()])?;
        drop(target);
        s.swap.present()?;
        s.dirty = false;
        if was_moving && s.rest {
            let (n, since, gap) = s.motion;
            trace(&format!(
                "glass: pane {} at rest after {n} frames in {:.0} ms, longest gap {:.1} ms",
                pane.id,
                since.elapsed().as_secs_f64() * 1000.0,
                gap * 1000.0
            ));
            if s.closing {
                // The surface draws its own control again; the pane covers it until it has.
                s.leaving = Some(HANDOVER);
                if let Some((hwnd, msg)) = s.opening.closed {
                    // SAFETY: as above.
                    let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), msg, WPARAM(0), LPARAM(0)) };
                }
            }
        }
        Ok(())
    }

    /// Takes the window off the screen and gives its memory back.
    fn hide(&mut self, i: usize) {
        let pane = &mut self.panes[i];
        if pane.scene.is_none() {
            return;
        }
        // SAFETY: this thread's window and visual.
        unsafe {
            let _ = ShowWindow(pane.window.hwnd, SW_HIDE);
            let _ = pane.window.visual.SetContent(None);
            let _ = pane.window.dcomp.Commit();
        }
        pane.scene = None;
        pane.shown.store(false, Ordering::Release);
        self.gpu.flush();
    }
}

fn dips(r: Rect, zero: (f32, f32), scale: f32) -> Rect {
    Rect::new((r.x - zero.0) / scale, (r.y - zero.1) / scale, r.w / scale, r.h / scale)
}

impl Scene {
    fn moving(&self) -> bool {
        self.dirty || self.gliding || !self.rest || self.leaving.is_some()
    }

    fn wake(&mut self) {
        if self.rest {
            self.rest = false;
            self.last = Instant::now();
            self.motion = (0, self.last, 0.0);
        }
    }

    fn close(&mut self) {
        if !self.closing {
            self.closing = true;
            self.light(None);
            self.wake();
            self.motion = (0, Instant::now(), 0.0);
            self.morph.turn(false);
        }
    }

    fn light(&mut self, glow: Option<Glow>) {
        if glow == self.lit {
            return;
        }
        if let Some(g) = glow.filter(|_| self.glow.1.x < 0.05 || self.opening.still) {
            self.glow.0 = [g.rect.x, g.rect.y, g.rect.w, g.rect.h].map(Spring::at);
        }
        self.lit = glow;
        if self.rest && !self.dirty && !self.gliding {
            self.last = Instant::now();
        }
        self.dirty = true;
    }

    /// Advances everything that moves.
    fn step(&mut self) {
        let now = Instant::now();
        let gap = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        let dt = gap.min(MAX_STEP);
        if !self.rest {
            if self.motion.0 > 0 {
                self.motion.2 = self.motion.2.max(gap);
            }
            self.motion.0 += 1;
            self.rest = !self.morph.step(dt);
        }
        // One highlight glides between rows instead of blinking.
        let dt = if self.opening.still { 10.0 } else { dt };
        let mut gliding = false;
        if let Some(g) = self.lit {
            self.radius = g.radius;
            for (edge, to) in self.glow.0.iter_mut().zip([g.rect.x, g.rect.y, g.rect.w, g.rect.h]) {
                gliding |= edge.step_within(LENGTH, to, 0.18, 0.86, dt);
            }
        }
        gliding |= self.glow.1.step(self.lit.map_or(0.0, |g| g.strength), 0.2, 1.0, dt);
        self.gliding = gliding;
    }

    /// How much of a pane without a button is left as it closes.
    fn veil(&self, sheet: Rect) -> f32 {
        if self.closing && self.opening.button.is_none() {
            ((sheet.w.max(sheet.h) - 40.0) / 120.0).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// The shader's constants for this moment. `None` once the pane has faded away.
    fn picture(&self) -> Option<(Frame, [Option<&Shown>; 3])> {
        let o = &self.opening;
        let scale = o.scale;
        let shift = point(self.zero.0 - self.area.0 as f32, self.zero.1 - self.area.1 as f32);
        let settled = self.rest && !self.closing;
        let (drops, layers, bend, tone) = if settled {
            let whole = Layer { origin: self.goal.origin(), scale: point(1.0, 1.0), opacity: 1.0, blur: 0.0 };
            (Drops { sheet: (self.goal, o.corner), button: Default::default(), melt: 0.0 }, [Layer::default(), whole], (0.0, 1.0), 0.0)
        } else {
            (self.morph.glass(), self.morph.layers(), self.morph.bend(), self.morph.tone())
        };
        let veil = self.veil(drops.sheet.0);
        if veil <= 0.0 {
            return None;
        }
        let place = |r: Rect| {
            let c = r.center() * scale + shift;
            [c.x, c.y, r.w.max(0.0) * 0.5 * scale, r.h.max(0.0) * 0.5 * scale]
        };
        let round = |(r, v): (Rect, f32)| v.min(r.shorter() * 0.5).max(0.0) * scale;
        let look = Recipe::regular(self.goal.shorter(), o.dark).toward(Recipe::regular(self.from.shorter(), o.dark), tone);
        let map = |l: &Layer| {
            let at: Point = l.origin * scale + shift;
            [at.x, at.y, l.scale.x, l.scale.y]
        };
        let [face, rows] = &layers;
        let (spots, seen) = &self.glow;
        let ink = if o.dark { [1.0, 1.0, 1.0, 0.133] } else { [0.0, 0.0, 0.0, 0.075] };
        let shade = look.shadow;
        let picture = &o.behind;
        let frame = Frame {
            sheet: place(drops.sheet.0),
            button: place(drops.button.0),
            outline: [round(drops.sheet), round(drops.button), drops.melt * scale, scale],
            refraction: look.refraction,
            face: look.face,
            fill: look.fill,
            shade: [shade[0], shade[1], shade[2], veil],
            behind: [
                (picture.at.0 - self.area.0) as f32,
                (picture.at.1 - self.area.1) as f32,
                picture.shown.size.0 as f32,
                picture.shown.size.1 as f32,
            ],
            from_map: map(face),
            into_map: map(rows),
            fade: [if o.button.is_some() { face.opacity } else { 0.0 }, face.blur * scale, rows.opacity, rows.blur * scale],
            bend: [bend.0, bend.1, self.radius * scale, 0.0],
            glow: [spots[0].x + o.inset, spots[1].x + o.inset, spots[2].x, spots[3].x].map(|v| v * scale),
            glow_ink: [ink[0], ink[1], ink[2], ink[3] * seen.x.clamp(0.0, 1.0)],
        };
        Some((frame, [Some(&picture.shown), o.button.as_ref().map(|b| &b.shown), Some(&o.contents.shown)]))
    }
}
