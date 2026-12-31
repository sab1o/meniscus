//! UI Automation for the painted file manager and picker. COM marshals calls into the picker apartment.
//! No paths travel in window messages. Use the same field and actions as Tab and Return.
#![allow(non_upper_case_globals)]

use super::{Files, page::wish::Stop, with};
use std::{cell::RefCell, collections::HashMap};
use crate::scene::Scene;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowRect};
use windows_core::{BOOL, BSTR, Error, HRESULT, IUnknown, Interface, IUnknownImpl, PCWSTR, Result, implement};

const STOPS: [Stop; 3] = [Stop::Name, Stop::Cancel, Stop::Ok];
const OPTIONS: ProviderOptions = ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0);

thread_local! {
    static PROVIDER: RefCell<HashMap<isize, IRawElementProviderSimple>> = RefCell::default();
}

pub(crate) fn object(hwnd: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if l.0 as i32 != UiaRootObjectId || read(hwnd, |_| ()).is_err() {
        return None;
    }
    let root = PROVIDER.with_borrow_mut(|slot| slot.entry(hwnd.0 as isize).or_insert_with(|| Picker { hwnd }.into()).clone());
    // SAFETY: a query from UIA for this window, with its live provider.
    Some(unsafe { UiaReturnRawElementProvider(hwnd, w, l, &root) })
}

pub(crate) fn disconnect(hwnd: HWND) {
    if let Some(root) = PROVIDER.with_borrow_mut(|all| all.remove(&(hwnd.0 as isize))) {
        // SAFETY: the picker is closing. Stop UIA retaining this window and apartment.
        unsafe {
            UiaReturnRawElementProvider(hwnd, WPARAM(0), LPARAM(0), None);
            let _ = UiaDisconnectProvider(&root);
        }
    }
}

fn unavailable() -> Error {
    HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into()
}

pub(crate) trait Nodes {
    fn ui(&self) -> &ui::Ui;
    fn name(&self) -> &'static str;
    fn first_node(&self) -> usize { 0 }
    fn end_node(&self) -> usize;
    fn first_row(&self) -> usize { self.end_node() }
    fn node_id(&self, i: usize) -> Option<String>;
    fn node_name(&self, i: usize) -> String;
    fn node_box(&self, i: usize) -> ui::Rect;
    fn node_value(&self, i: usize) -> String;
    fn node_enabled(&self, i: usize) -> bool;
    fn node_selected(&self, _: usize) -> bool { false }
    fn select_node(&mut self, _: usize, _: Option<bool>) -> bool { false }
    fn set_node(&mut self, i: usize, text: &str) -> bool;
    fn act_node(&mut self, i: usize, focus: bool);
    fn focused(&self) -> Option<usize>;
}

impl Nodes for Files {
    fn ui(&self) -> &ui::Ui { &self.ui }
    fn name(&self) -> &'static str { if self.wish.is_some() { "MeniscusPicker" } else { "MeniscusFiles" } }
    fn first_node(&self) -> usize { self.first_node() }
    fn end_node(&self) -> usize { self.end_node() }
    fn first_row(&self) -> usize { self.first_row() }
    fn node_id(&self, i: usize) -> Option<String> { self.node_id(i) }
    fn node_name(&self, i: usize) -> String { self.node_name(i) }
    fn node_box(&self, i: usize) -> ui::Rect { self.node_box(i) }
    fn node_value(&self, i: usize) -> String { self.node_value(i) }
    fn node_enabled(&self, i: usize) -> bool { self.node_enabled(i) }
    fn node_selected(&self, i: usize) -> bool { self.node_selected(i) }
    fn select_node(&mut self, i: usize, add: Option<bool>) -> bool { self.select_node(i, add) }
    fn set_node(&mut self, i: usize, text: &str) -> bool { self.set_node(i, text) }
    fn act_node(&mut self, i: usize, focus: bool) { self.act_node(i, focus); }
    fn focused(&self) -> Option<usize> {
        if !self.picker_ready() { return None; }
        match self.picker_focus() {
            Some(Stop::Kind) => Some(6),
            Some(s) => STOPS.iter().position(|stop| s == *stop),
            None => (self.first_row()..self.end_node()).find(|i| self.node_selected(*i)),
        }
    }
}

fn access<T>(hwnd: HWND, update: bool, op: impl FnOnce(&mut dyn Nodes) -> T) -> Result<T> {
    let mut op = Some(op);
    if let Some(result) = with(|win| {
        if win.hwnd != hwnd { return None; }
        let result = op.take()?(&mut win.files);
        if update { win.again(); }
        Some(result)
    }).flatten() { return Ok(result); }
    crate::window::accessible(hwnd, update, |scene: &mut Scene| op.unwrap()(scene)).ok_or_else(unavailable)
}

fn read<T>(hwnd: HWND, f: impl FnOnce(&dyn Nodes) -> T) -> Result<T> {
    access(hwnd, false, |nodes| f(nodes))
}

fn change(hwnd: HWND, f: impl FnOnce(&mut dyn Nodes)) -> Result<()> {
    access(hwnd, true, f)
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot, Agile = false)]
struct Picker {
    hwnd: HWND,
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IValueProvider, IInvokeProvider, ISelectionItemProvider, Agile = false)]
struct Control {
    hwnd: HWND,
    root: IRawElementProviderFragmentRoot,
    index: usize,
    key: String,
    item: bool,
}

fn control(hwnd: HWND, root: IRawElementProviderFragmentRoot, index: usize) -> Result<IRawElementProviderFragment> {
    let (key, item) = read(hwnd, |f| (f.node_id(index), index >= f.first_row()))?;
    Ok(Control { hwnd, root, index, key: key.ok_or_else(unavailable)?, item }.into())
}

impl Control_Impl {
    fn valid(&self) -> Result<()> {
        if read(self.hwnd, |f| f.node_id(self.index).as_ref() == Some(&self.key))? { Ok(()) } else { Err(unavailable()) }
    }

    fn modify(&self, op: impl FnOnce(&mut dyn Nodes) -> bool) -> Result<()> {
        self.valid()?;
        let mut done = false;
        change(self.hwnd, |f| { if f.node_enabled(self.index) { done = op(f); } })?;
        if done { Ok(()) } else { Err(E_INVALIDARG.into()) }
    }

    fn value(&self) -> bool { matches!(self.key.as_str(), "FileName" | "Address" | "FileType" | "Search") }
}

impl Picker_Impl {
    fn child(&self, index: usize) -> Result<IRawElementProviderFragment> {
        control(self.hwnd, self.to_interface(), index)
    }
}

impl IRawElementProviderSimple_Impl for Picker_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> { Ok(OPTIONS) }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> { Err(Error::empty()) }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match id {
            UIA_ControlTypePropertyId => UIA_WindowControlTypeId.0.into(),
            UIA_IsDialogPropertyId => (read(self.hwnd, |f| f.name())? == "MeniscusPicker").into(),
            UIA_AutomationIdPropertyId => read(self.hwnd, |f| f.name())?.into(),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: the HWND is that of the host, on its thread.
        unsafe { UiaHostProviderFromHwnd(self.hwnd) }
    }
}

impl IRawElementProviderFragment_Impl for Picker_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        match direction {
            NavigateDirection_FirstChild => self.child(read(self.hwnd, |f| f.first_node())?),
            NavigateDirection_LastChild => self.child(read(self.hwnd, |f| f.end_node())? - 1),
            _ => Err(Error::empty()),
        }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let mut area = RECT::default();
        // SAFETY: a query into a local rectangle.
        unsafe { GetWindowRect(self.hwnd, &mut area)? };
        Ok(UiaRect { left: area.left.into(), top: area.top.into(), width: (area.right-area.left).into(), height: (area.bottom-area.top).into() })
    }
    fn SetFocus(&self) -> Result<()> { change(self.hwnd, |f| { if f.node_enabled(f.first_node()) { f.act_node(f.first_node(), true); } }) }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> { Ok(self.to_interface()) }
}

impl IRawElementProviderFragmentRoot_Impl for Picker_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        for i in read(self.hwnd, |f| f.first_node()..f.end_node())? {
            let r = bounds(self.hwnd, i)?;
            if x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height {
                return self.child(i);
            }
        }
        Ok(self.to_interface())
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let index = read(self.hwnd, |f| f.focused())?;
        self.child(index.ok_or_else(Error::empty)?)
    }
}

fn bounds(hwnd: HWND, index: usize) -> Result<UiaRect> {
    let mut origin = POINT::default();
    // SAFETY: a local point in client pixels.
    unsafe { ClientToScreen(hwnd, &mut origin).ok()? };
    read(hwnd, |f| {
        let r = if index >= f.first_node() && index < f.end_node() { f.node_box(index) } else { ui::Rect::default() };
        let x = f.ui().across(r.x).min(f.ui().across(r.right()));
        let px = |d: f32| f64::from(d * f.ui().board.scale);
        UiaRect { left: f64::from(origin.x) + px(x), top: f64::from(origin.y) + px(r.y), width: px(r.w), height: px(r.h) }
    })
}

impl IRawElementProviderSimple_Impl for Control_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> { Ok(OPTIONS) }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> { Err(Error::empty()) }
    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        self.valid()?;
        match (self.index, pattern) {
            (_, UIA_SelectionItemPatternId) if self.item => self.to_interface::<ISelectionItemProvider>().cast(),
            (_, UIA_ValuePatternId) if self.value() => self.to_interface::<IValueProvider>().cast(),
            (_, UIA_InvokePatternId) if !matches!(self.key.as_str(), "FileName" | "Search") => self.to_interface::<IInvokeProvider>().cast(),
            _ => Err(Error::empty()),
        }
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.valid()?;
        let edit = self.value();
        let combo = self.key == "FileType";
        read(self.hwnd, |f| match id {
            UIA_AutomationIdPropertyId => self.key.as_str().into(),
            UIA_NamePropertyId => f.node_name(self.index).as_str().into(),
            UIA_ControlTypePropertyId => if self.item { UIA_ListItemControlTypeId } else if combo { UIA_ComboBoxControlTypeId } else if edit { UIA_EditControlTypeId } else { UIA_ButtonControlTypeId }.0.into(),
            UIA_ClassNamePropertyId => if self.item { "ListItem" } else if combo { "ComboBox" } else if edit { "Edit" } else { "Button" }.into(),
            UIA_IsEnabledPropertyId => f.node_enabled(self.index).into(),
            UIA_IsOffscreenPropertyId => (f.node_box(self.index).h <= 0.0).into(),
            UIA_IsSelectionItemPatternAvailablePropertyId => self.item.into(),
            UIA_SelectionItemIsSelectedPropertyId if self.item => f.node_selected(self.index).into(),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId | UIA_IsKeyboardFocusablePropertyId => true.into(),
            UIA_IsValuePatternAvailablePropertyId => edit.into(),
            UIA_IsInvokePatternAvailablePropertyId => (!matches!(self.key.as_str(), "FileName" | "Search")).into(),
            UIA_ValueValuePropertyId if edit => f.node_value(self.index).as_str().into(),
            UIA_HasKeyboardFocusPropertyId => {
                // SAFETY: a plain query.
                (unsafe { GetForegroundWindow() } == self.hwnd && f.focused() == Some(self.index)).into()
            }
            _ => VARIANT::default(),
        })
    }
}

impl IRawElementProviderFragment_Impl for Control_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let index = match direction {
            NavigateDirection_Parent => return self.root.cast(),
            NavigateDirection_PreviousSibling if self.index > read(self.hwnd, |f| f.first_node())? => self.index - 1,
            NavigateDirection_NextSibling if self.index + 1 < read(self.hwnd, |f| f.end_node())? => self.index + 1,
            _ => return Err(Error::empty()),
        };
        control(self.hwnd, self.root.clone(), index)
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        // SAFETY: two signed integers, handed to UIA on success and released here on failure.
        unsafe {
            let ids = SafeArrayCreateVector(VT_I4, 0, 2);
            if ids.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            for (i, value) in [UiaAppendRuntimeId as i32, self.index as i32 + 1].into_iter().enumerate() {
                if let Err(e) = SafeArrayPutElement(ids, &(i as i32), (&raw const value).cast()) {
                    let _ = SafeArrayDestroy(ids);
                    return Err(e);
                }
            }
            Ok(ids)
        }
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> { Ok(std::ptr::null_mut()) }
    fn BoundingRectangle(&self) -> Result<UiaRect> { self.valid()?; bounds(self.hwnd, self.index) }
    fn SetFocus(&self) -> Result<()> { self.modify(|f| { f.act_node(self.index, true); true }) }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> { Ok(self.root.clone()) }
}

impl IValueProvider_Impl for Control_Impl {
    fn IsReadOnly(&self) -> Result<BOOL> { Ok((!self.value()).into()) }
    fn Value(&self) -> Result<BSTR> {
        self.valid()?;
        if !self.value() { return Err(E_NOTIMPL.into()); }
        read(self.hwnd, |f| BSTR::from(f.node_value(self.index).as_str()))
    }
    fn SetValue(&self, val: &PCWSTR) -> Result<()> {
        if !self.value() || val.is_null() { return Err(E_INVALIDARG.into()); }
        // SAFETY: UIA supplies a terminated UTF-16 string for the duration of the call.
        let text = unsafe { val.to_string() }.map_err(|_| Error::from(E_INVALIDARG))?;
        if text.contains(['\r', '\n', '\t']) { return Err(E_INVALIDARG.into()); }
        self.modify(|f| f.set_node(self.index, &text))
    }
}

impl IInvokeProvider_Impl for Control_Impl {
    fn Invoke(&self) -> Result<()> {
        if matches!(self.key.as_str(), "FileName" | "Search") { return Err(E_NOTIMPL.into()); }
        self.modify(|f| { f.act_node(self.index, false); true })
    }
}

impl ISelectionItemProvider_Impl for Control_Impl {
    fn Select(&self) -> Result<()> { self.modify(|f| f.select_node(self.index, None)) }
    fn AddToSelection(&self) -> Result<()> { self.modify(|f| f.select_node(self.index, Some(true))) }
    fn RemoveFromSelection(&self) -> Result<()> { self.modify(|f| f.select_node(self.index, Some(false))) }
    fn IsSelected(&self) -> Result<BOOL> {
        self.valid()?;
        read(self.hwnd, |f| f.node_selected(self.index).into())
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> { self.root.cast() }
}
