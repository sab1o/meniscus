//! Stands in for Windows' window to open and save files, inside the programs that ask for one. It
//! starts `Meniscus.exe --pick`, tells it what is asked for and hands over what was picked.
//!
//! Every program with such a window loads this, so it does as little as it can: Windows' own window is
//! made as well and told everything, and is shown whenever ours cannot do what is asked for. Nothing
//! here may panic through to the program.
#![cfg(windows)]

mod ask;
mod custom;

use custom::{Control, Custom, What};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::OnceLock;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Ole::{IOleWindow, IOleWindow_Impl};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyDescriptionList, IPropertyStore};
use windows::Win32::UI::Shell::*;
use windows_core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, IUnknownImpl, Interface, PCWSTR, PWSTR, Ref, Result, implement, s, w};

type GetClass = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;

/// Windows' own maker of these windows, whatever the registry says.
fn windows_own(class: &GUID) -> Result<IClassFactory> {
    static MAKER: OnceLock<Option<GetClass>> = OnceLock::new();
    // SAFETY: a library of Windows that stays loaded, and its entry with its signature.
    let make = MAKER.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("comdlg32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        GetProcAddress(lib, s!("DllGetClassObject")).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, GetClass>(f))
    });
    let make = (*make).ok_or(CLASS_E_CLASSNOTAVAILABLE)?;
    let mut out = std::ptr::null_mut();
    // SAFETY: as documented; the pointer is owned by what is made of it.
    unsafe {
        make(class, &IClassFactory::IID, &mut out).ok()?;
        Ok(IClassFactory::from_raw(out))
    }
}

#[derive(Default)]
struct State {
    /// The kinds of files: names, and what they are like.
    types: Vec<(String, String)>,
    typ: u32,
    options: Option<FILEOPENDIALOGOPTIONS>,
    folder: String,
    instead: String,
    name: String,
    title: String,
    ok: String,
    cancel: String,
    label: String,
    ext: String,
    events: Vec<(u32, IFileDialogEvents)>,
    /// The controls it added of its own.
    custom: Custom,
    /// What was picked.
    picked: Vec<String>,
}

/// What both windows have in common: Windows' own, and what it was told.
struct Core {
    real: IFileDialog,
    save: bool,
    state: RefCell<State>,
    /// The program wants something ours does not have.
    special: Cell<bool>,
    /// Ours was shown last: what it picked counts.
    ours: Cell<bool>,
    /// Closed by the program, with this.
    closed: Cell<Option<HRESULT>>,
}

fn text(p: &PCWSTR) -> String {
    // SAFETY: a string of the caller, or none.
    if p.is_null() { String::new() } else { unsafe { p.to_string() }.unwrap_or_default() }
}

fn path_of(item: &IShellItem) -> String {
    // SAFETY: the string is freed once it is copied.
    unsafe {
        let Ok(p) = item.GetDisplayName(SIGDN_FILESYSPATH) else { return String::new() };
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

fn item(path: &str) -> Result<IShellItem> {
    // SAFETY: a plain call with a string of ours. A file to save is not there yet: that has to do too.
    unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(path), None).or_else(|e| {
            // Made from the words of the path alone, without looking for the file.
            let id = SHSimpleIDListFromPath(&HSTRING::from(path));
            if id.is_null() {
                return Err(e);
            }
            let made = SHCreateItemFromIDList(id);
            CoTaskMemFree(Some(id.cast()));
            made
        })
    }
}

fn given(s: &str) -> Result<PWSTR> {
    let v: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
    // SAFETY: memory of the size it is filled with; the caller frees it.
    unsafe {
        let p = CoTaskMemAlloc(v.len() * 2).cast::<u16>();
        if p.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        p.copy_from_nonoverlapping(v.as_ptr(), v.len());
        Ok(PWSTR(p))
    }
}

impl Core {
    fn new(class: &GUID, save: bool) -> Result<Self> {
        // SAFETY: a plain call.
        let real = unsafe { windows_own(class)?.CreateInstance::<_, IFileDialog>(None)? };
        Ok(Self { real, save, state: RefCell::default(), special: Cell::new(false), ours: Cell::new(false), closed: Cell::new(None) })
    }

    fn own<T: Interface>(&self) -> Result<T> {
        self.special.set(true);
        self.real.cast()
    }

    fn customize(&self) -> Result<IFileDialogCustomize> {
        self.real.cast()
    }

    fn add(&self, id: u32, what: What, label: &PCWSTR) {
        self.state.borrow_mut().custom.add(id, what, text(label));
    }

    fn edit(&self, id: u32, change: impl FnOnce(&mut Control)) {
        if let Some(c) = self.state.borrow_mut().custom.get(id) {
            change(c);
        }
    }

    /// What ours has for a control, once ours was shown; before that Windows' own knows.
    fn chosen<T>(&self, id: u32, of: impl FnOnce(&Control) -> T) -> Option<T> {
        if !self.ours.get() {
            return None;
        }
        self.state.borrow_mut().custom.get(id).map(|c| of(c))
    }

    fn options(&self) -> FILEOPENDIALOGOPTIONS {
        // SAFETY: a plain call.
        self.state.borrow().options.or_else(|| unsafe { self.real.GetOptions() }.ok()).unwrap_or_default()
    }

    fn first(&self) -> Result<IShellItem> {
        let path = self.state.borrow().picked.first().cloned();
        item(&path.ok_or(E_UNEXPECTED)?)
    }

    fn all(&self) -> Result<IShellItemArray> {
        let picked = self.state.borrow().picked.clone();
        let mut ids = Vec::new();
        for p in &picked {
            // SAFETY: each list is freed below.
            ids.push(unsafe { SHGetIDListFromObject(&item(p)?)? });
        }
        let lists: Vec<_> = ids.iter().map(|p| p.cast_const()).collect();
        // SAFETY: as many lists as told.
        unsafe {
            let all = SHCreateShellItemArrayFromIDLists(&lists);
            ids.iter().for_each(|p| CoTaskMemFree(Some(p.cast())));
            all
        }
    }

    /// Ours if it can, else Windows' own.
    fn show(&self, this: &IFileDialog, owner: HWND) -> Result<()> {
        self.ours.set(false);
        self.closed.set(None);
        if !self.special.get() && self.state.borrow().custom.fits() && !ask::apart() {
            let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ask::run(self, this, owner)));
            if let Ok(Some(done)) = got {
                self.ours.set(true);
                return done;
            }
        }
        // SAFETY: the window of the program, as it came.
        unsafe { self.real.Show(Some(owner)) }
    }
}

/// The program's own controls. Windows' window hears of every one of them, so that its rules and its
/// errors hold, and they are kept for ours.
macro_rules! customized {
    ($class:ident) => {
        impl IFileDialogCustomize_Impl for $class {
            fn EnableOpenDropDown(&self, id: u32) -> Result<()> {
                unsafe { self.0.customize()?.EnableOpenDropDown(id)? };
                self.0.add(id, What::Drop, &PCWSTR::null());
                Ok(())
            }
            fn AddMenu(&self, id: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.AddMenu(id, *s)? };
                self.0.add(id, What::Menu, s);
                Ok(())
            }
            fn AddPushButton(&self, id: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.AddPushButton(id, *s)? };
                self.0.add(id, What::Button, s);
                Ok(())
            }
            fn AddComboBox(&self, id: u32) -> Result<()> {
                unsafe { self.0.customize()?.AddComboBox(id)? };
                self.0.add(id, What::Combo, &PCWSTR::null());
                Ok(())
            }
            fn AddRadioButtonList(&self, id: u32) -> Result<()> {
                unsafe { self.0.customize()?.AddRadioButtonList(id)? };
                self.0.add(id, What::Radio, &PCWSTR::null());
                Ok(())
            }
            fn AddCheckButton(&self, id: u32, s: &PCWSTR, on: BOOL) -> Result<()> {
                unsafe { self.0.customize()?.AddCheckButton(id, *s, on.as_bool())? };
                self.0.add(id, What::Check, s);
                self.0.edit(id, |c| c.on = on.as_bool());
                Ok(())
            }
            fn AddEditBox(&self, id: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.AddEditBox(id, *s)? };
                self.0.add(id, What::Edit, &PCWSTR::null());
                self.0.edit(id, |c| c.text = text(s));
                Ok(())
            }
            fn AddSeparator(&self, id: u32) -> Result<()> {
                unsafe { self.0.customize()?.AddSeparator(id)? };
                self.0.add(id, What::Line, &PCWSTR::null());
                Ok(())
            }
            fn AddText(&self, id: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.AddText(id, *s)? };
                self.0.add(id, What::Text, s);
                Ok(())
            }
            fn StartVisualGroup(&self, id: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.StartVisualGroup(id, *s)? };
                self.0.state.borrow_mut().custom.start_group(id, text(s));
                Ok(())
            }
            fn EndVisualGroup(&self) -> Result<()> {
                unsafe { self.0.customize()?.EndVisualGroup()? };
                self.0.state.borrow_mut().custom.end_group();
                Ok(())
            }
            fn SetControlLabel(&self, id: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.SetControlLabel(id, *s)? };
                self.0.edit(id, |c| c.label = text(s));
                Ok(())
            }
            fn GetControlState(&self, id: u32) -> Result<CDCONTROLSTATEF> {
                unsafe { self.0.customize()?.GetControlState(id) }
            }
            fn SetControlState(&self, id: u32, state: CDCONTROLSTATEF) -> Result<()> {
                unsafe { self.0.customize()?.SetControlState(id, state)? };
                self.0.edit(id, |c| c.state = state.0);
                Ok(())
            }
            fn GetEditBoxText(&self, id: u32) -> Result<*mut u16> {
                let ours = self.0.chosen(id, |c| c.text.clone());
                match ours {
                    Some(t) => given(&t).map(|p| p.0),
                    None => unsafe { self.0.customize()?.GetEditBoxText(id) },
                }
            }
            fn SetEditBoxText(&self, id: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.SetEditBoxText(id, *s)? };
                self.0.edit(id, |c| c.text = text(s));
                Ok(())
            }
            fn GetCheckButtonState(&self, id: u32) -> Result<BOOL> {
                match self.0.chosen(id, |c| c.on) {
                    Some(on) => Ok(on.into()),
                    None => unsafe { self.0.customize()?.GetCheckButtonState(id) },
                }
            }
            fn SetCheckButtonState(&self, id: u32, on: BOOL) -> Result<()> {
                unsafe { self.0.customize()?.SetCheckButtonState(id, on.as_bool())? };
                self.0.edit(id, |c| c.on = on.as_bool());
                Ok(())
            }
            fn AddControlItem(&self, id: u32, item: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.AddControlItem(id, item, *s)? };
                self.0.edit(id, |c| c.add_item(item, text(s)));
                Ok(())
            }
            fn RemoveControlItem(&self, id: u32, item: u32) -> Result<()> {
                unsafe { self.0.customize()?.RemoveControlItem(id, item)? };
                self.0.edit(id, |c| c.remove_item(item));
                Ok(())
            }
            fn RemoveAllControlItems(&self, id: u32) -> Result<()> {
                unsafe { self.0.customize()?.RemoveAllControlItems(id)? };
                self.0.edit(id, |c| c.remove_items());
                Ok(())
            }
            fn GetControlItemState(&self, id: u32, item: u32) -> Result<CDCONTROLSTATEF> {
                unsafe { self.0.customize()?.GetControlItemState(id, item) }
            }
            fn SetControlItemState(&self, id: u32, item: u32, state: CDCONTROLSTATEF) -> Result<()> {
                unsafe { self.0.customize()?.SetControlItemState(id, item, state)? };
                self.0.edit(id, |c| c.item_state(item, state.0));
                Ok(())
            }
            fn GetSelectedControlItem(&self, id: u32) -> Result<u32> {
                match self.0.chosen(id, |c| c.selected) {
                    Some(item) => item.ok_or(E_FAIL.into()),
                    None => unsafe { self.0.customize()?.GetSelectedControlItem(id) },
                }
            }
            fn SetSelectedControlItem(&self, id: u32, item: u32) -> Result<()> {
                unsafe { self.0.customize()?.SetSelectedControlItem(id, item)? };
                self.0.edit(id, |c| c.selected = Some(item));
                Ok(())
            }
            fn SetControlItemText(&self, id: u32, item: u32, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.customize()?.SetControlItemText(id, item, *s)? };
                self.0.edit(id, |c| c.item_text(item, text(s)));
                Ok(())
            }
            fn MakeProminent(&self, id: u32) -> Result<()> {
                // Where it stands in Windows' window; ours has them all in one row.
                unsafe { self.0.customize()?.MakeProminent(id) }
            }
        }
    };
}

/// What both classes do alike.
macro_rules! common {
    ($class:ident, $own:ident) => {
        impl IModalWindow_Impl for $class {
            fn Show(&self, owner: HWND) -> Result<()> {
                self.0.show(&self.to_interface::<$own>().cast::<IFileDialog>()?, owner)
            }
        }

        impl IFileDialog_Impl for $class {
            fn SetFileTypes(&self, n: u32, all: *const COMDLG_FILTERSPEC) -> Result<()> {
                if all.is_null() && n > 0 {
                    return Err(E_INVALIDARG.into());
                }
                // SAFETY: as many as the caller says.
                let list = if n == 0 { &[] } else { unsafe { std::slice::from_raw_parts(all, n as usize) } };
                unsafe { self.0.real.SetFileTypes(list)? };
                self.0.state.borrow_mut().types = list.iter().map(|t| (text(&t.pszName), text(&t.pszSpec))).collect();
                Ok(())
            }
            fn SetFileTypeIndex(&self, n: u32) -> Result<()> {
                unsafe { self.0.real.SetFileTypeIndex(n)? };
                self.0.state.borrow_mut().typ = n;
                Ok(())
            }
            fn GetFileTypeIndex(&self) -> Result<u32> {
                if self.0.ours.get() { Ok(self.0.state.borrow().typ) } else { unsafe { self.0.real.GetFileTypeIndex() } }
            }
            fn Advise(&self, events: Ref<IFileDialogEvents>) -> Result<u32> {
                let events = events.ok()?;
                let cookie = unsafe { self.0.real.Advise(events)? };
                self.0.state.borrow_mut().events.push((cookie, events.clone()));
                Ok(cookie)
            }
            fn Unadvise(&self, cookie: u32) -> Result<()> {
                let gone = {
                    let mut s = self.0.state.borrow_mut();
                    s.events.iter().position(|e| e.0 == cookie).map(|i| s.events.remove(i))
                };
                drop(gone);
                unsafe { self.0.real.Unadvise(cookie) }
            }
            fn SetOptions(&self, o: FILEOPENDIALOGOPTIONS) -> Result<()> {
                unsafe { self.0.real.SetOptions(o)? };
                self.0.state.borrow_mut().options = Some(o);
                Ok(())
            }
            fn GetOptions(&self) -> Result<FILEOPENDIALOGOPTIONS> {
                unsafe { self.0.real.GetOptions() }
            }
            fn SetDefaultFolder(&self, i: Ref<IShellItem>) -> Result<()> {
                unsafe { self.0.real.SetDefaultFolder(i.ok()?)? };
                self.0.state.borrow_mut().instead = path_of(i.ok()?);
                Ok(())
            }
            fn SetFolder(&self, i: Ref<IShellItem>) -> Result<()> {
                unsafe { self.0.real.SetFolder(i.ok()?)? };
                self.0.state.borrow_mut().folder = path_of(i.ok()?);
                Ok(())
            }
            fn GetFolder(&self) -> Result<IShellItem> {
                if self.0.ours.get() { unsafe { self.0.first()?.GetParent() } } else { unsafe { self.0.real.GetFolder() } }
            }
            fn GetCurrentSelection(&self) -> Result<IShellItem> {
                if self.0.ours.get() { self.0.first() } else { unsafe { self.0.real.GetCurrentSelection() } }
            }
            fn SetFileName(&self, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.real.SetFileName(*s)? };
                self.0.state.borrow_mut().name = text(s);
                Ok(())
            }
            fn GetFileName(&self) -> Result<PWSTR> {
                if self.0.ours.get() { given(&self.0.state.borrow().name) } else { unsafe { self.0.real.GetFileName() } }
            }
            fn SetTitle(&self, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.real.SetTitle(*s)? };
                self.0.state.borrow_mut().title = text(s);
                Ok(())
            }
            fn SetOkButtonLabel(&self, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.real.SetOkButtonLabel(*s)? };
                self.0.state.borrow_mut().ok = text(s);
                Ok(())
            }
            fn SetFileNameLabel(&self, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.real.SetFileNameLabel(*s)? };
                self.0.state.borrow_mut().label = text(s);
                Ok(())
            }
            fn GetResult(&self) -> Result<IShellItem> {
                if self.0.ours.get() { self.0.first() } else { unsafe { self.0.real.GetResult() } }
            }
            fn AddPlace(&self, i: Ref<IShellItem>, at: FDAP) -> Result<()> {
                unsafe { self.0.real.AddPlace(i.ok()?, at) }
            }
            fn SetDefaultExtension(&self, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.real.SetDefaultExtension(*s)? };
                self.0.state.borrow_mut().ext = text(s);
                Ok(())
            }
            fn Close(&self, hr: HRESULT) -> Result<()> {
                self.0.closed.set(Some(hr));
                if self.0.ours.get() { Ok(()) } else { unsafe { self.0.real.Close(hr) } }
            }
            fn SetClientGuid(&self, id: *const GUID) -> Result<()> {
                unsafe { self.0.real.SetClientGuid(id) }
            }
            fn ClearClientData(&self) -> Result<()> {
                unsafe { self.0.real.ClearClientData() }
            }
            fn SetFilter(&self, f: Ref<IShellItemFilter>) -> Result<()> {
                self.0.special.set(true);
                unsafe { self.0.real.SetFilter(f.as_ref()) }
            }
        }

        impl IFileDialog2_Impl for $class {
            fn SetCancelButtonLabel(&self, s: &PCWSTR) -> Result<()> {
                unsafe { self.0.real.cast::<IFileDialog2>()?.SetCancelButtonLabel(*s)? };
                self.0.state.borrow_mut().cancel = text(s);
                Ok(())
            }
            fn SetNavigationRoot(&self, i: Ref<IShellItem>) -> Result<()> {
                unsafe { self.0.own::<IFileDialog2>()?.SetNavigationRoot(i.as_ref()) }
            }
        }

        impl IOleWindow_Impl for $class {
            fn GetWindow(&self) -> Result<HWND> {
                if self.0.ours.get() { Err(E_FAIL.into()) } else { unsafe { self.0.real.cast::<IOleWindow>()?.GetWindow() } }
            }
            fn ContextSensitiveHelp(&self, on: BOOL) -> Result<()> {
                unsafe { self.0.real.cast::<IOleWindow>()?.ContextSensitiveHelp(on.as_bool()) }
            }
        }

        customized!($class);
    };
}

#[implement(IFileOpenDialog, IFileDialog2, IFileDialogCustomize, IOleWindow, Agile = false)]
struct Open(Core);

#[implement(IFileSaveDialog, IFileDialog2, IFileDialogCustomize, IOleWindow, Agile = false)]
struct Save(Core);

common!(Open_Impl, IFileOpenDialog);
common!(Save_Impl, IFileSaveDialog);

impl IFileOpenDialog_Impl for Open_Impl {
    fn GetResults(&self) -> Result<IShellItemArray> {
        if self.0.ours.get() { self.0.all() } else { unsafe { self.0.real.cast::<IFileOpenDialog>()?.GetResults() } }
    }
    fn GetSelectedItems(&self) -> Result<IShellItemArray> {
        if self.0.ours.get() { self.0.all() } else { unsafe { self.0.real.cast::<IFileOpenDialog>()?.GetSelectedItems() } }
    }
}

impl IFileSaveDialog_Impl for Save_Impl {
    fn SetSaveAsItem(&self, i: Ref<IShellItem>) -> Result<()> {
        let i = i.ok()?;
        unsafe { self.0.real.cast::<IFileSaveDialog>()?.SetSaveAsItem(i)? };
        let path = path_of(i);
        if let Some((dir, name)) = path.rsplit_once('\\') {
            let mut s = self.0.state.borrow_mut();
            (s.folder, s.name) = (dir.into(), name.into());
        }
        Ok(())
    }
    fn SetProperties(&self, p: Ref<IPropertyStore>) -> Result<()> {
        unsafe { self.0.real.cast::<IFileSaveDialog>()?.SetProperties(p.as_ref()) }
    }
    fn SetCollectedProperties(&self, p: Ref<IPropertyDescriptionList>, on: BOOL) -> Result<()> {
        // Fields for an author or tags in the window. Ours goes without: Paint asks for them, and saves as well.
        unsafe { self.0.real.cast::<IFileSaveDialog>()?.SetCollectedProperties(p.as_ref(), on.as_bool()) }
    }
    fn GetProperties(&self) -> Result<IPropertyStore> {
        unsafe { self.0.real.cast::<IFileSaveDialog>()?.GetProperties() }
    }
    fn ApplyProperties(&self, i: Ref<IShellItem>, p: Ref<IPropertyStore>, w: HWND, sink: Ref<IFileOperationProgressSink>) -> Result<()> {
        unsafe { self.0.real.cast::<IFileSaveDialog>()?.ApplyProperties(i.as_ref(), p.as_ref(), w, sink.as_ref()) }
    }
}

#[implement(IClassFactory, Agile = false)]
struct Maker(GUID);

impl IClassFactory_Impl for Maker_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: an output of the caller, checked above.
        unsafe { *out = std::ptr::null_mut() };
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let save = self.0 == FileSaveDialog;
        let core = Core::new(&self.0, save)?;
        let made: IUnknown = if save { Save(core).into() } else { Open(core).into() };
        // SAFETY: as above.
        unsafe {
            if made.query(iid, out).is_ok() {
                return Ok(());
            }
            // Something of Windows' own that ours does not know: its own window has it.
            windows_own(&self.0)?.CreateInstance::<_, IUnknown>(None)?.query(iid, out).ok()
        }
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// Makes the maker of the two windows.
///
/// # Safety
/// As COM calls it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if class.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked above.
    unsafe {
        *out = std::ptr::null_mut();
        if *class != FileOpenDialog && *class != FileSaveDialog {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        IUnknown::from(Maker(*class)).query(iid, out)
    }
}

/// It stays: a program that has asked once asks again.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
