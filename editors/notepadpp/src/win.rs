//! The parts of Win32, Scintilla and the Notepad++ plugin interface the
//! plugin uses. Values come from `Scintilla.h`, `Notepad_plus_msgs.h`
//! and `PluginInterface.h`.

#![allow(unsafe_code, non_snake_case, dead_code)]

use std::ffi::c_void;

pub type Hwnd = *mut c_void;

#[link(name = "user32")]
unsafe extern "system" {
    pub fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    pub fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, kind: u32) -> i32;
    pub fn SetTimer(
        hwnd: Hwnd,
        id: usize,
        elapse: u32,
        func: Option<unsafe extern "system" fn(Hwnd, u32, usize, u32)>,
    ) -> usize;
    pub fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
    /// `point` is a `POINT`: x, y in screen pixels.
    pub fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    fn DialogBoxIndirectParamW(
        instance: Hwnd,
        template: *const c_void,
        parent: Hwnd,
        proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        param: isize,
    ) -> isize;
    fn EndDialog(dialog: Hwnd, result: isize) -> i32;
    fn GetDlgItem(dialog: Hwnd, id: i32) -> Hwnd;
    fn GetDlgItemTextW(dialog: Hwnd, id: i32, text: *mut u16, max: i32) -> u32;
    fn SetDlgItemTextW(dialog: Hwnd, id: i32, text: *const u16) -> i32;
    fn SetFocus(hwnd: Hwnd) -> Hwnd;
    fn FindWindowExW(parent: Hwnd, after: Hwnd, class: *const u16, title: *const u16) -> Hwnd;
    pub fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
    fn RegisterClassW(class: *const WndClassW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Hwnd,
        menu: Hwnd,
        instance: Hwnd,
        param: *mut c_void,
    ) -> Hwnd;
    pub fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn MoveWindow(hwnd: Hwnd, x: i32, y: i32, width: i32, height: i32, repaint: i32) -> i32;
    pub fn ScreenToClient(hwnd: Hwnd, point: *mut [i32; 2]) -> i32;
    pub fn InvalidateRect(hwnd: Hwnd, rect: *const c_void, erase: i32) -> i32;
    pub fn CreatePopupMenu() -> Hwnd;
    pub fn AppendMenuW(menu: Hwnd, flags: u32, id: usize, text: *const u16) -> i32;
    pub fn TrackPopupMenu(
        menu: Hwnd,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: Hwnd,
        rect: *const c_void,
    ) -> i32;
    pub fn DestroyMenu(menu: Hwnd) -> i32;
}

#[repr(C)]
struct InitCommonControlsExArgs {
    size: u32,
    classes: u32,
}

#[link(name = "comctl32")]
unsafe extern "system" {
    fn InitCommonControlsEx(args: *const InitCommonControlsExArgs) -> i32;
    fn ImageList_Create(width: i32, height: i32, flags: u32, initial: i32, grow: i32) -> Hwnd;
    fn ImageList_Add(list: Hwnd, image: Hwnd, mask: Hwnd) -> i32;
}

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDIBSection(
        dc: Hwnd,
        info: *const BitmapInfoHeader,
        usage: u32,
        bits: *mut *mut c_void,
        section: Hwnd,
        offset: u32,
    ) -> Hwnd;
    fn DeleteObject(object: Hwnd) -> i32;
    fn GetStockObject(kind: i32) -> Hwnd;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDpiForWindow(hwnd: Hwnd) -> u32;
}

const ILC_COLOR32: u32 = 0x20;

/// The pixels on screen of `units` at 96 DPI, in `hwnd`'s DPI.
pub fn scaled(hwnd: Hwnd, units: usize) -> usize {
    // SAFETY: asks about a window; 0 when it is not one.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as usize;
    (units * dpi + 48) / 96
}

/// An image list of `count` square images of `size` pixels, from their
/// 0xAARRGGBB pixels, each image's rows top first, one image after another.
pub fn image_list(size: usize, count: usize, pixels: &[u32]) -> Hwnd {
    assert_eq!(pixels.len(), size * size * count);
    let header = BitmapInfoHeader {
        size: std::mem::size_of::<BitmapInfoHeader>() as u32,
        width: (size * count) as i32,
        // Negative: top-down rows.
        height: -(size as i32),
        planes: 1,
        bit_count: 32,
        compression: 0,
        size_image: 0,
        x_pels_per_meter: 0,
        y_pels_per_meter: 0,
        clr_used: 0,
        clr_important: 0,
    };
    // SAFETY: a DIB section of `size * count` by `size` 32-bit pixels, all
    // written below; the image list copies the bitmap, which is then freed.
    unsafe {
        let list = ImageList_Create(size as i32, size as i32, ILC_COLOR32, count as i32, 0);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            std::ptr::null_mut(),
            &header,
            0,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if bitmap.is_null() || bits.is_null() {
            return list;
        }
        let out = std::slice::from_raw_parts_mut(bits.cast::<u32>(), size * size * count);
        for image in 0..count {
            for y in 0..size {
                for x in 0..size {
                    out[y * size * count + image * size + x] =
                        pixels[image * size * size + y * size + x];
                }
            }
        }
        ImageList_Add(list, bitmap, std::ptr::null_mut());
        DeleteObject(bitmap);
        list
    }
}

const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const COLOR_WINDOW: usize = 5;
const ICC_TREEVIEW_CLASSES: u32 = 0x2;
const TVS_HASBUTTONS: u32 = 0x1;
const TVS_HASLINES: u32 = 0x2;
const TVS_LINESATROOT: u32 = 0x4;
const TVS_SHOWSELALWAYS: u32 = 0x20;
pub const WM_SIZE: u32 = 0x5;
pub const WM_NOTIFY: u32 = 0x4E;
pub const WM_CONTEXTMENU: u32 = 0x7B;
pub const WM_SETREDRAW: u32 = 0xB;
pub const WM_TIMER: u32 = 0x113;
pub const MF_STRING: u32 = 0x0;
pub const MF_GRAYED: u32 = 0x1;
pub const MF_SEPARATOR: u32 = 0x800;
pub const TPM_RETURNCMD: u32 = 0x100;
pub const TPM_RIGHTBUTTON: u32 = 0x2;
pub const VK_RETURN: u16 = 0x0D;

/// A hidden child window of `parent` handled by `proc`, holding a tree view
/// that fills it; returns both.
/// A panel window with a search box above a tree view: the window, the
/// search box and the tree.
pub fn tree_window(name: &str, parent: Hwnd, proc: WndProc) -> (Hwnd, Hwnd, Hwnd) {
    let class_name = wide(name);
    let tree_class = wide("SysTreeView32");
    let edit_class = wide("EDIT");
    let cue = wide("Search");
    // SAFETY: the class and windows are created with valid, NUL-terminated
    // names; the class may already exist if the plugin was loaded before.
    unsafe {
        let args = InitCommonControlsExArgs {
            size: std::mem::size_of::<InitCommonControlsExArgs>() as u32,
            classes: ICC_TREEVIEW_CLASSES,
        };
        InitCommonControlsEx(&args);
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WndClassW {
            style: 0,
            wnd_proc: Some(proc),
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: std::ptr::null_mut(),
            cursor: std::ptr::null_mut(),
            background: (COLOR_WINDOW + 1) as Hwnd,
            menu_name: std::ptr::null(),
            class_name: class_name.as_ptr(),
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_CHILD | WS_CLIPCHILDREN,
            0,
            0,
            200,
            400,
            parent,
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        );
        let tree = CreateWindowExW(
            0,
            tree_class.as_ptr(),
            std::ptr::null(),
            WS_CHILD
                | WS_VISIBLE
                | TVS_HASBUTTONS
                | TVS_HASLINES
                | TVS_LINESATROOT
                | TVS_SHOWSELALWAYS,
            0,
            0,
            200,
            400,
            window,
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        );
        let search = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            edit_class.as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL,
            0,
            0,
            200,
            24,
            window,
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        );
        SendMessageW(
            search,
            WM_SETFONT,
            GetStockObject(DEFAULT_GUI_FONT) as usize,
            0,
        );
        SendMessageW(search, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
        (window, search, tree)
    }
}

/// The text of a window, such as an edit box.
pub fn window_text(hwnd: Hwnd) -> String {
    let length = send(hwnd, WM_GETTEXTLENGTH, 0, 0).max(0) as usize;
    let mut text = vec![0u16; length + 1];
    let got = send(hwnd, WM_GETTEXT, text.len(), text.as_mut_ptr() as isize).max(0) as usize;
    String::from_utf16_lossy(&text[..got.min(length)])
}

const WS_EX_CLIENTEDGE: u32 = 0x200;
const WM_SETFONT: u32 = 0x30;
const WM_GETTEXT: u32 = 0xD;
const WM_GETTEXTLENGTH: u32 = 0xE;
const EM_SETCUEBANNER: u32 = 0x1501;
const DEFAULT_GUI_FONT: i32 = 17;
pub const EN_CHANGE: usize = 0x300;

// CommCtrl.h: tree views.

pub type TreeItem = isize;

#[repr(C)]
pub struct TvItem {
    pub mask: u32,
    pub item: TreeItem,
    pub state: u32,
    pub state_mask: u32,
    pub text: *mut u16,
    pub text_max: i32,
    pub image: i32,
    pub selected_image: i32,
    pub children: i32,
    pub param: isize,
}

#[repr(C)]
pub struct TvInsertStruct {
    pub parent: TreeItem,
    pub insert_after: TreeItem,
    pub item: TvItem,
}

#[repr(C)]
pub struct TvHitTestInfo {
    pub point: [i32; 2],
    pub flags: u32,
    pub item: TreeItem,
}

/// `NMTVKEYDOWN`.
#[repr(C)]
pub struct TvKeyDown {
    pub header: NotifyHeader,
    pub key: u16,
    pub flags: u32,
}

const TVM_FIRST: u32 = 0x1100;
pub const TVM_DELETEITEM: u32 = TVM_FIRST + 1;
pub const TVM_EXPAND: u32 = TVM_FIRST + 2;
pub const TVM_SETIMAGELIST: u32 = TVM_FIRST + 9;
pub const TVM_GETNEXTITEM: u32 = TVM_FIRST + 10;
pub const TVM_SELECTITEM: u32 = TVM_FIRST + 11;
pub const TVM_HITTEST: u32 = TVM_FIRST + 17;
pub const TVM_ENSUREVISIBLE: u32 = TVM_FIRST + 20;
pub const TVM_GETITEMSTATE: u32 = TVM_FIRST + 39;
pub const TVM_INSERTITEMW: u32 = TVM_FIRST + 50;
pub const TVM_GETITEMW: u32 = TVM_FIRST + 62;
pub const TVM_SETITEMW: u32 = TVM_FIRST + 63;
pub const TVIF_STATE: u32 = 0x8;
pub const TVIS_BOLD: u32 = 0x10;
pub const TVI_ROOT: TreeItem = -0x10000;
pub const TVI_LAST: TreeItem = -0xFFFE;
pub const TVIF_TEXT: u32 = 0x1;
pub const TVIF_IMAGE: u32 = 0x2;
pub const TVIF_PARAM: u32 = 0x4;
pub const TVIF_SELECTEDIMAGE: u32 = 0x20;
pub const TVIS_EXPANDED: usize = 0x20;
pub const TVE_EXPAND: usize = 0x2;
pub const TVGN_CARET: usize = 0x9;
pub const NM_DBLCLK: u32 = -3i32 as u32;
pub const TVN_KEYDOWN: u32 = -412i32 as u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Hwnd;
    fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut Hwnd) -> i32;
}

type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

#[repr(C)]
struct WndClassW {
    style: u32,
    wnd_proc: Option<WndProc>,
    cls_extra: i32,
    wnd_extra: i32,
    instance: Hwnd,
    icon: Hwnd,
    cursor: Hwnd,
    background: Hwnd,
    menu_name: *const u16,
    class_name: *const u16,
}

const HWND_MESSAGE: isize = -3;
const GET_MODULE_HANDLE_EX_FLAG_PIN: u32 = 0x1;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x4;
const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x2;
pub const WM_APP: u32 = 0x8000;

/// A hidden window that only receives messages, handled by `proc`, for
/// other threads to post to.
pub fn message_window(name: &str, proc: WndProc) -> Hwnd {
    let class_name = wide(name);
    // SAFETY: the class and window are created with valid, NUL-terminated
    // names; the class may already exist if the plugin was loaded before.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WndClassW {
            style: 0,
            wnd_proc: Some(proc),
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: std::ptr::null_mut(),
            cursor: std::ptr::null_mut(),
            background: std::ptr::null_mut(),
            menu_name: std::ptr::null(),
            class_name: class_name.as_ptr(),
        };
        RegisterClassW(&class);
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE as Hwnd,
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        )
    }
}

/// Keeps the plugin loaded until Notepad++ exits, so that its thread never
/// runs code that was unloaded.
pub fn pin_module() {
    let mut module: Hwnd = std::ptr::null_mut();
    // SAFETY: with FROM_ADDRESS, the name is an address inside this module.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            pin_module as *const u16,
            &mut module,
        );
    }
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: Hwnd,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> Hwnd;
}

const SW_SHOWNORMAL: i32 = 1;

/// Opens `path` with its default application, such as a browser for an
/// HTML page. Returns whether that worked.
pub fn shell_open(owner: Hwnd, path: &std::path::Path) -> bool {
    let operation = wide("open");
    let file = wide(&path.to_string_lossy());
    // SAFETY: both strings are NUL-terminated and live across the call;
    // the other pointers may be null.
    let result = unsafe {
        ShellExecuteW(
            owner,
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Values above 32 mean success.
    result as usize > 32
}

pub const MB_OK: u32 = 0x0;
pub const MB_OKCANCEL: u32 = 0x1;
pub const MB_ICONQUESTION: u32 = 0x20;
pub const MB_ICONWARNING: u32 = 0x30;
pub const MB_ICONINFORMATION: u32 = 0x40;
pub const IDOK: i32 = 1;
pub const IDCANCEL: i32 = 2;

// PluginInterface.h

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NppData {
    pub npp: Hwnd,
    pub scintilla_main: Hwnd,
    pub scintilla_second: Hwnd,
}

#[repr(C)]
pub struct ShortcutKey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: u8,
}

pub const MENU_ITEM_SIZE: usize = 64;

#[repr(C)]
pub struct FuncItem {
    pub name: [u16; MENU_ITEM_SIZE],
    pub func: Option<extern "C" fn()>,
    pub cmd_id: i32,
    pub init_checked: bool,
    pub shortcut: *mut ShortcutKey,
}

// Scintilla.h

#[repr(C)]
pub struct NotifyHeader {
    pub hwnd_from: Hwnd,
    pub id_from: usize,
    pub code: u32,
}

/// The start of `SCNotification`, up to `listType`; the plugin reads no
/// further fields.
#[repr(C)]
pub struct ScNotification {
    pub nmhdr: NotifyHeader,
    pub position: isize,
    pub ch: i32,
    pub modifiers: i32,
    pub modification_type: i32,
    pub text: *const u8,
    pub length: isize,
    pub lines_added: isize,
    pub message: i32,
    pub wparam: usize,
    pub lparam: isize,
    pub line: isize,
    pub fold_level_now: i32,
    pub fold_level_prev: i32,
    pub margin: i32,
    pub list_type: i32,
}

pub const SCI_GETLENGTH: u32 = 2006;
pub const SCI_GETCURRENTPOS: u32 = 2008;
pub const SCI_GETANCHOR: u32 = 2009;
pub const SCI_GOTOPOS: u32 = 2025;
pub const SCI_AUTOCSHOW: u32 = 2100;
pub const SCI_AUTOCCANCEL: u32 = 2101;
pub const SCI_AUTOCACTIVE: u32 = 2102;
pub const SCI_AUTOCSETSEPARATOR: u32 = 2106;
pub const SCI_AUTOCGETSEPARATOR: u32 = 2107;
pub const SCI_AUTOCSETIGNORECASE: u32 = 2115;
pub const SCI_USERLISTSHOW: u32 = 2117;
pub const SCI_STYLESETFORE: u32 = 2051;
pub const SCI_STYLESETBACK: u32 = 2052;
pub const SCI_STYLESETITALIC: u32 = 2054;
pub const SCI_STYLESETSIZE: u32 = 2055;
pub const SCI_STYLESETFONT: u32 = 2056;
pub const SCI_BEGINUNDOACTION: u32 = 2078;
pub const SCI_ENDUNDOACTION: u32 = 2079;
pub const SCI_INDICSETSTYLE: u32 = 2080;
pub const SCI_INDICSETFORE: u32 = 2082;
pub const SCI_GETCOLUMN: u32 = 2129;
pub const SCI_GETCODEPAGE: u32 = 2137;
pub const SCI_GETFIRSTVISIBLELINE: u32 = 2152;
pub const SCI_GETSELECTIONSTART: u32 = 2143;
pub const SCI_GETSELECTIONEND: u32 = 2145;
pub const SCI_SETSEL: u32 = 2160;
pub const SCI_LINEFROMPOSITION: u32 = 2166;
pub const SCI_SCROLLCARET: u32 = 2169;
pub const SCI_REPLACETARGET: u32 = 2194;
pub const SCI_CALLTIPSHOW: u32 = 2200;
pub const SCI_CALLTIPCANCEL: u32 = 2201;
pub const SCI_CALLTIPACTIVE: u32 = 2202;
pub const SCI_CALLTIPSETHLT: u32 = 2204;
pub const SCI_CALLTIPSETPOSITION: u32 = 2213;
pub const SCI_ENSUREVISIBLE: u32 = 2232;
pub const SCI_SETMOUSEDWELLTIME: u32 = 2264;
pub const SCI_GETMOUSEDWELLTIME: u32 = 2265;
pub const SCI_WORDSTARTPOSITION: u32 = 2266;
pub const SCI_WORDENDPOSITION: u32 = 2267;
pub const SCI_AUTOCGETTYPESEPARATOR: u32 = 2285;
pub const SCI_AUTOCSETTYPESEPARATOR: u32 = 2286;
pub const SCI_REGISTERIMAGE: u32 = 2405;
pub const SCI_FINDCOLUMN: u32 = 2456;
pub const SCI_STYLEGETFORE: u32 = 2481;
pub const SCI_STYLEGETBACK: u32 = 2482;
pub const SCI_STYLEGETITALIC: u32 = 2484;
pub const SCI_STYLEGETSIZE: u32 = 2485;
pub const SCI_STYLEGETFONT: u32 = 2486;
pub const SCI_SETINDICATORCURRENT: u32 = 2500;
pub const SCI_INDICATORFILLRANGE: u32 = 2504;
pub const SCI_INDICATORCLEARRANGE: u32 = 2505;
pub const SCI_INDICSETUNDER: u32 = 2510;
pub const SCI_INDICSETALPHA: u32 = 2523;
pub const SCI_INDICSETOUTLINEALPHA: u32 = 2558;
pub const SCI_GETCHARACTERPOINTER: u32 = 2520;
pub const SCI_ANNOTATIONSETTEXT: u32 = 2540;
pub const SCI_ANNOTATIONSETSTYLE: u32 = 2542;
pub const SCI_ANNOTATIONCLEARALL: u32 = 2547;
pub const SCI_ANNOTATIONSETVISIBLE: u32 = 2548;
pub const SCI_ANNOTATIONGETVISIBLE: u32 = 2549;
pub const SCI_ANNOTATIONSETSTYLEOFFSET: u32 = 2550;
pub const SCI_ANNOTATIONGETSTYLEOFFSET: u32 = 2551;
pub const SCI_ALLOCATEEXTENDEDSTYLES: u32 = 2553;
pub const SCI_SETFIRSTVISIBLELINE: u32 = 2613;
pub const SCI_AUTOCSETORDER: u32 = 2660;
pub const SCI_AUTOCGETORDER: u32 = 2661;
pub const SCI_SETTARGETRANGE: u32 = 2686;

pub const SC_CP_UTF8: isize = 65001;
pub const STYLE_DEFAULT: usize = 32;
pub const INDIC_SQUIGGLEPIXMAP: isize = 13;
pub const INDIC_ROUNDBOX: isize = 7;
pub const INDIC_TEXTFORE: isize = 17;
pub const SC_ORDER_CUSTOM: usize = 2;
pub const ANNOTATION_STANDARD: usize = 1;
pub const SC_TIME_FOREVER: isize = 10_000_000;
pub const SCI_SETMODEVENTMASK: u32 = 2359;
pub const SCI_GETLINECOUNT: u32 = 2154;
pub const SCI_POSITIONFROMLINE: u32 = 2167;
pub const SCI_DOCLINEFROMVISIBLE: u32 = 2221;
pub const SCI_VISIBLEFROMDOCLINE: u32 = 2220;
pub const SCI_LINESONSCREEN: u32 = 2370;
pub const SCI_GETMODEVENTMASK: u32 = 2378;
pub const SC_MOD_CHANGEINDICATOR: isize = 0x4000;
pub const SC_MOD_INSERTTEXT: i32 = 0x1;
pub const SC_MOD_DELETETEXT: i32 = 0x2;

pub const SCN_CHARADDED: u32 = 2001;
pub const SCN_UPDATEUI: u32 = 2007;
pub const SCN_MODIFIED: u32 = 2008;
pub const SCN_DWELLSTART: u32 = 2016;
pub const SCN_DWELLEND: u32 = 2017;
pub const SCN_USERLISTSELECTION: u32 = 2014;
pub const SCN_AUTOCCANCELLED: u32 = 2025;
pub const SCN_FOCUSIN: u32 = 2028;
pub const SCN_AUTOCCOMPLETED: u32 = 2030;
pub const SCN_AUTOCSELECTIONCHANGE: u32 = 2032;

// Notepad_plus_msgs.h

const WM_USER: u32 = 0x400;
const NPPMSG: u32 = WM_USER + 1000;
pub const NPPM_GETCURRENTSCINTILLA: u32 = NPPMSG + 4;
pub const NPPM_SWITCHTOFILE: u32 = NPPMSG + 37;
const NPPM_SETSTATUSBAR: u32 = NPPMSG + 24;
const STATUSBAR_DOC_TYPE: usize = 0;
const SB_GETTEXTLENGTHW: u32 = WM_USER + 12;
const SB_GETTEXTW: u32 = WM_USER + 13;
pub const NPPM_SETMENUITEMCHECK: u32 = NPPMSG + 40;
pub const NPPM_DMMSHOW: u32 = NPPMSG + 30;
pub const NPPM_DMMHIDE: u32 = NPPMSG + 31;
pub const NPPM_DMMUPDATEDISPINFO: u32 = NPPMSG + 32;
pub const NPPM_DMMREGASDCKDLG: u32 = NPPMSG + 33;
pub const NPPM_DARKMODESUBCLASSANDTHEME: u32 = NPPMSG + 112;
/// `NppDarkMode::dmfInit` and `dmfHandleChange`.
pub const DARK_MODE_INIT: usize = 0xB;
pub const DARK_MODE_CHANGE: usize = 0xC;
/// `DWS_DF_CONT_RIGHT`: docked on the right at first.
pub const DOCK_RIGHT: u32 = 1 << 28;
/// `DWS_ADDINFO`: the title shows `add_info` after the name.
pub const DOCK_ADD_INFO: u32 = 0x4;
/// The dock manager's notification that the user closed a panel.
pub const DMN_CLOSE: u32 = 1050 + 1;
pub const SCI_GRABFOCUS: u32 = 2400;

/// `tTbData`: a panel to dock.
#[repr(C)]
pub struct DockData {
    pub client: Hwnd,
    pub name: *const u16,
    /// The menu entry that shows the panel, which Notepad++ runs at startup
    /// when the panel was open at exit.
    pub dlg_id: i32,
    pub mask: u32,
    pub icon: Hwnd,
    pub add_info: *const u16,
    pub float_rect: [i32; 4],
    pub prev_cont: i32,
    pub module_name: *const u16,
}
pub const NPPM_GETPLUGINSCONFIGDIR: u32 = NPPMSG + 46;
pub const NPPM_GETFULLPATHFROMBUFFERID: u32 = NPPMSG + 58;
pub const NPPM_GETCURRENTBUFFERID: u32 = NPPMSG + 60;
pub const NPPM_GETBUFFERLANGTYPE: u32 = NPPMSG + 64;
pub const NPPM_SETBUFFERLANGTYPE: u32 = NPPMSG + 65;
pub const NPPM_DOOPEN: u32 = NPPMSG + 77;
pub const NPPM_ALLOCATEINDICATOR: u32 = NPPMSG + 113;

/// `L_TEXT` in `enum LangType`: plain text.
pub const L_TEXT: isize = 0;
/// `L_C` in `enum LangType`.
pub const L_C: isize = 2;
/// `L_TCL` in `enum LangType`.
pub const L_TCL: isize = 29;
/// `L_VHDL` in `enum LangType`.
pub const L_VHDL: isize = 38;
/// `L_VERILOG` in `enum LangType`.
pub const L_VERILOG: isize = 43;

const NPPN_FIRST: u32 = 1000;
pub const NPPN_READY: u32 = NPPN_FIRST + 1;
pub const NPPN_FILEBEFORECLOSE: u32 = NPPN_FIRST + 3;
pub const NPPN_FILEBEFORESAVE: u32 = NPPN_FIRST + 7;
pub const NPPN_FILESAVED: u32 = NPPN_FIRST + 8;
pub const NPPN_SHUTDOWN: u32 = NPPN_FIRST + 9;
pub const NPPN_BUFFERACTIVATED: u32 = NPPN_FIRST + 10;
pub const NPPN_LANGCHANGED: u32 = NPPN_FIRST + 11;
pub const NPPN_DARKMODECHANGED: u32 = NPPN_FIRST + 27;

/// A NUL-terminated UTF-16 string.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub fn send(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: every message the plugin sends takes plain values, or
    // pointers to buffers that outlive the call.
    unsafe { SendMessageW(hwnd, msg, wparam, lparam) }
}

/// The text of the first field of Notepad++'s status bar, the file type.
pub fn status_text(npp: Hwnd) -> Option<String> {
    let class = wide("msctls_statusbar32");
    // SAFETY: the class name is NUL-terminated and lives across the call.
    let bar = unsafe { FindWindowExW(npp, std::ptr::null_mut(), class.as_ptr(), std::ptr::null()) };
    if bar.is_null() {
        return None;
    }
    let length = (send(bar, SB_GETTEXTLENGTHW, STATUSBAR_DOC_TYPE, 0) & 0xFFFF) as usize;
    let mut text = vec![0u16; length + 1];
    send(
        bar,
        SB_GETTEXTW,
        STATUSBAR_DOC_TYPE,
        text.as_mut_ptr() as isize,
    );
    text.truncate(length);
    Some(String::from_utf16_lossy(&text))
}

/// Replaces the first field of Notepad++'s status bar, the file type.
pub fn set_status_text(npp: Hwnd, text: &str) {
    let text = wide(text);
    send(
        npp,
        NPPM_SETSTATUSBAR,
        STATUSBAR_DOC_TYPE,
        text.as_ptr() as isize,
    );
}

pub fn message_box(owner: Hwnd, text: &str, kind: u32) {
    let text = wide(text);
    let caption = wide("vfl");
    // SAFETY: both strings are NUL-terminated and live across the call.
    unsafe { MessageBoxW(owner, text.as_ptr(), caption.as_ptr(), kind) };
}

pub fn confirm(owner: Hwnd, text: &str) -> bool {
    let text = wide(text);
    let caption = wide("vfl");
    // SAFETY: both strings are NUL-terminated and live across the call.
    let answer = unsafe {
        MessageBoxW(
            owner,
            text.as_ptr(),
            caption.as_ptr(),
            MB_OKCANCEL | MB_ICONQUESTION,
        )
    };
    answer == IDOK
}

// A one-line input box, built in memory since the plugin has no resource
// file.

const EDIT_ID: i32 = 100;

thread_local! {
    /// The text of the open input box: the initial text, then the answer.
    static INPUT: std::cell::RefCell<Option<Vec<u16>>> = const { std::cell::RefCell::new(None) };
}

const WS_POPUP: u32 = 0x8000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_VSCROLL: u32 = 0x0020_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const DS_MODALFRAME: u32 = 0x80;
const DS_SETFONT: u32 = 0x40;
const DS_CENTER: u32 = 0x800;
const ES_AUTOHSCROLL: u32 = 0x80;
const BS_DEFPUSHBUTTON: u32 = 0x1;
const BUTTON: u16 = 0x80;
const EDIT: u16 = 0x81;
const STATIC: u16 = 0x82;
const LISTBOX: u16 = 0x83;
const COMBOBOX: u16 = 0x85;
const WM_INITDIALOG: u32 = 0x110;
pub const WM_COMMAND: u32 = 0x111;

/// One control of a dialog template: style, x, y, width, height in dialog
/// units, id, class, text.
type Item<'a> = (u32, [u16; 4], i32, u16, &'a str);

/// A dialog template in memory, since the plugin has no resource file.
fn template(title: &str, size: [u16; 2], items: &[Item]) -> Vec<u32> {
    let mut t: Vec<u16> = Vec::new();
    let push_u32 = |t: &mut Vec<u16>, v: u32| {
        t.push(v as u16);
        t.push((v >> 16) as u16);
    };
    let push_str = |t: &mut Vec<u16>, s: &str| t.extend(s.encode_utf16().chain(Some(0)));
    push_u32(
        &mut t,
        WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME | DS_SETFONT | DS_CENTER,
    );
    push_u32(&mut t, 0);
    t.push(items.len() as u16);
    t.extend([0, 0, size[0], size[1]]);
    t.push(0); // no menu
    t.push(0); // default class
    push_str(&mut t, title);
    t.push(9); // font size
    push_str(&mut t, "Segoe UI");
    for &(style, rect, id, class, text) in items {
        if t.len() % 2 == 1 {
            t.push(0);
        }
        push_u32(&mut t, style | WS_CHILD | WS_VISIBLE);
        push_u32(&mut t, 0);
        t.extend(rect);
        t.push(id as u16);
        t.extend([0xFFFF, class]);
        push_str(&mut t, text);
        t.push(0); // no creation data
    }
    // DWORD-aligned, as Windows requires.
    t.chunks(2)
        .map(|c| c[0] as u32 | (c.get(1).copied().unwrap_or(0) as u32) << 16)
        .collect()
}

/// Asks for one line of text. `None` when cancelled.
pub fn input_box(owner: Hwnd, title: &str, prompt: &str, initial: &str) -> Option<String> {
    let words = template(
        title,
        [240, 62],
        &[
            (0, [7, 7, 226, 10], -1, STATIC, prompt),
            (
                WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                [7, 19, 226, 13],
                EDIT_ID,
                EDIT,
                "",
            ),
            (
                WS_TABSTOP | BS_DEFPUSHBUTTON,
                [129, 40, 50, 14],
                IDOK,
                BUTTON,
                "OK",
            ),
            (WS_TABSTOP, [183, 40, 50, 14], IDCANCEL, BUTTON, "Cancel"),
        ],
    );

    INPUT.with(|i| *i.borrow_mut() = Some(initial.encode_utf16().chain(Some(0)).collect()));
    // SAFETY: the template is well formed and outlives the modal call;
    // the dialog procedure only touches its own controls.
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(std::ptr::null()),
            words.as_ptr().cast(),
            owner,
            Some(input_proc),
            0,
        )
    };
    let text = INPUT.with(|i| i.borrow_mut().take());
    if result != IDOK as isize {
        return None;
    }
    let text = text?;
    let len = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    Some(String::from_utf16_lossy(&text[..len]))
}

unsafe extern "system" fn input_proc(
    dialog: Hwnd,
    msg: u32,
    wparam: usize,
    _lparam: isize,
) -> isize {
    const EM_SETSEL: u32 = 0xB1;
    match msg {
        WM_INITDIALOG => {
            INPUT.with(|i| {
                if let Some(text) = i.borrow().as_ref() {
                    // SAFETY: the text is NUL-terminated.
                    unsafe { SetDlgItemTextW(dialog, EDIT_ID, text.as_ptr()) };
                }
            });
            // SAFETY: plain calls on the dialog's own edit control.
            unsafe {
                let edit = GetDlgItem(dialog, EDIT_ID);
                SendMessageW(edit, EM_SETSEL, 0, -1);
                SetFocus(edit);
            }
            // Focus was set here.
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            if id == IDOK {
                let mut buffer = vec![0u16; 1024];
                // SAFETY: the buffer holds `len` characters.
                unsafe { GetDlgItemTextW(dialog, EDIT_ID, buffer.as_mut_ptr(), 1024) };
                INPUT.with(|i| *i.borrow_mut() = Some(buffer));
            }
            if id == IDOK || id == IDCANCEL {
                // SAFETY: ends this modal dialog.
                unsafe { EndDialog(dialog, id as isize) };
                return 1;
            }
            0
        }
        _ => 0,
    }
}

// A list of settings, each picked from a list or typed.

const LIST_ID: i32 = 110;
const VALUE_ID: i32 = 111;
const HELP_ID: i32 = 112;
const CLEAR_ID: i32 = 113;

/// One setting of [`settings_box`].
pub struct Setting {
    pub name: String,
    /// The values to pick from; any other can be typed.
    pub choices: Vec<String>,
    pub help: String,
    /// `None`: not set.
    pub value: Option<String>,
}

/// Says whether the values are acceptable, or why not.
pub type Check = Box<dyn Fn(&[Option<String>]) -> Result<(), String>>;

struct SettingsBox {
    settings: Vec<Setting>,
    check: Check,
    /// The setting the value box shows.
    shown: usize,
    /// Filling the value box: its changes are not the user's.
    filling: bool,
    not_set: String,
    title: String,
}

thread_local! {
    static SETTINGS: std::cell::RefCell<Option<SettingsBox>> = const { std::cell::RefCell::new(None) };
}

/// Shows `settings` to change, on row `start`, `not_set` naming the empty value. Their
/// values once OK is pressed and `check` accepts them; `None` when
/// cancelled.
pub fn settings_box(
    owner: Hwnd,
    title: &str,
    intro: &str,
    not_set: &str,
    settings: Vec<Setting>,
    start: usize,
    check: Check,
) -> Option<Vec<Option<String>>> {
    const LBS_NOTIFY: u32 = 0x1;
    const LBS_NOINTEGRALHEIGHT: u32 = 0x100;
    const CBS_DROPDOWN: u32 = 0x2;
    const CBS_AUTOHSCROLL: u32 = 0x40;
    let words = template(
        title,
        [400, 250],
        &[
            (0, [7, 7, 386, 18], -1, STATIC, intro),
            (
                WS_BORDER | WS_VSCROLL | WS_TABSTOP | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT,
                [7, 28, 220, 196],
                LIST_ID,
                LISTBOX,
                "",
            ),
            (0, [234, 28, 159, 10], -1, STATIC, "Value:"),
            (
                WS_VSCROLL | WS_TABSTOP | CBS_DROPDOWN | CBS_AUTOHSCROLL,
                [234, 40, 159, 120],
                VALUE_ID,
                COMBOBOX,
                "",
            ),
            (0, [234, 60, 159, 164], HELP_ID, STATIC, ""),
            (WS_TABSTOP, [7, 229, 60, 14], CLEAR_ID, BUTTON, "Clear all"),
            (
                WS_TABSTOP | BS_DEFPUSHBUTTON,
                [289, 229, 50, 14],
                IDOK,
                BUTTON,
                "OK",
            ),
            (WS_TABSTOP, [343, 229, 50, 14], IDCANCEL, BUTTON, "Cancel"),
        ],
    );
    let shown = start.min(settings.len().saturating_sub(1));
    SETTINGS.with(|b| {
        *b.borrow_mut() = Some(SettingsBox {
            settings,
            check,
            shown,
            filling: false,
            not_set: not_set.to_owned(),
            title: title.to_owned(),
        })
    });
    // SAFETY: the template is well formed and outlives the modal call;
    // the dialog procedure only touches its own controls.
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(std::ptr::null()),
            words.as_ptr().cast(),
            owner,
            Some(settings_proc),
            0,
        )
    };
    let state = SETTINGS.with(|b| b.borrow_mut().take())?;
    (result == IDOK as isize).then(|| state.settings.into_iter().map(|s| s.value).collect())
}

fn row(setting: &Setting) -> Vec<u16> {
    let text = match &setting.value {
        Some(value) => format!("{} = {value}", setting.name),
        None => setting.name.clone(),
    };
    wide(&text)
}

/// The text of a dialog control.
fn item_text(dialog: Hwnd, id: i32) -> String {
    let mut buffer = vec![0u16; 1024];
    // SAFETY: the buffer holds 1024 characters.
    let len = unsafe { GetDlgItemTextW(dialog, id, buffer.as_mut_ptr(), 1024) } as usize;
    String::from_utf16_lossy(&buffer[..len.min(1024)])
}

/// Shows setting `i` in the value box and its help.
fn show_setting(dialog: Hwnd, b: &mut SettingsBox, i: usize) {
    const CB_ADDSTRING: u32 = 0x143;
    const CB_RESETCONTENT: u32 = 0x14B;
    b.shown = i;
    b.filling = true;
    let setting = &b.settings[i];
    // SAFETY: plain calls on the dialog's own controls, with NUL-terminated text.
    unsafe {
        let combo = GetDlgItem(dialog, VALUE_ID);
        SendMessageW(combo, CB_RESETCONTENT, 0, 0);
        for choice in std::iter::once(&b.not_set).chain(&setting.choices) {
            let text = wide(choice);
            SendMessageW(combo, CB_ADDSTRING, 0, text.as_ptr() as isize);
        }
        let value = wide(setting.value.as_deref().unwrap_or(&b.not_set));
        SetDlgItemTextW(dialog, VALUE_ID, value.as_ptr());
        let help = wide(&format!("{}\n\n{}", setting.name, setting.help));
        SetDlgItemTextW(dialog, HELP_ID, help.as_ptr());
    }
    b.filling = false;
}

/// Puts the value box's text into the shown setting, and its row.
fn take_value(dialog: Hwnd, b: &mut SettingsBox, text: String) {
    const LB_DELETESTRING: u32 = 0x182;
    const LB_INSERTSTRING: u32 = 0x181;
    const LB_SETCURSEL: u32 = 0x186;
    let text = text.trim();
    let i = b.shown;
    b.settings[i].value = (!text.is_empty() && text != b.not_set).then(|| text.to_owned());
    let row = row(&b.settings[i]);
    // SAFETY: plain calls on the dialog's own list, with NUL-terminated text.
    unsafe {
        let list = GetDlgItem(dialog, LIST_ID);
        SendMessageW(list, LB_DELETESTRING, i, 0);
        SendMessageW(list, LB_INSERTSTRING, i, row.as_ptr() as isize);
        SendMessageW(list, LB_SETCURSEL, i, 0);
    }
}

unsafe extern "system" fn settings_proc(
    dialog: Hwnd,
    msg: u32,
    wparam: usize,
    _lparam: isize,
) -> isize {
    const LB_ADDSTRING: u32 = 0x180;
    const LB_RESETCONTENT: u32 = 0x184;
    const LB_SETCURSEL: u32 = 0x186;
    const LB_GETCURSEL: u32 = 0x188;
    const LBN_SELCHANGE: usize = 1;
    const CBN_SELCHANGE: usize = 1;
    const CBN_EDITCHANGE: usize = 5;
    const CB_GETCURSEL: u32 = 0x147;
    const CB_GETLBTEXT: u32 = 0x148;
    let fill = |b: &mut SettingsBox| {
        // SAFETY: plain calls on the dialog's own list, with NUL-terminated text.
        unsafe {
            let list = GetDlgItem(dialog, LIST_ID);
            SendMessageW(list, LB_RESETCONTENT, 0, 0);
            for setting in &b.settings {
                let row = row(setting);
                SendMessageW(list, LB_ADDSTRING, 0, row.as_ptr() as isize);
            }
            SendMessageW(list, LB_SETCURSEL, b.shown, 0);
        }
        let shown = b.shown;
        show_setting(dialog, b, shown);
    };
    SETTINGS.with(|cell| {
        // Busy: a message sent while one is handled (a message box, or a
        // control notifying of its own change).
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return 0;
        };
        let Some(b) = guard.as_mut() else {
            return 0;
        };
        match msg {
            WM_INITDIALOG => {
                fill(b);
                1
            }
            WM_COMMAND => {
                let (id, code) = ((wparam & 0xFFFF) as i32, (wparam >> 16) & 0xFFFF);
                match (id, code) {
                    (LIST_ID, LBN_SELCHANGE) => {
                        // SAFETY: a plain call on the dialog's own list.
                        let i = unsafe {
                            SendMessageW(GetDlgItem(dialog, LIST_ID), LB_GETCURSEL, 0, 0)
                        };
                        if i >= 0 && (i as usize) < b.settings.len() {
                            show_setting(dialog, b, i as usize);
                        }
                    }
                    (VALUE_ID, CBN_EDITCHANGE) if !b.filling => {
                        let text = item_text(dialog, VALUE_ID);
                        take_value(dialog, b, text);
                    }
                    (VALUE_ID, CBN_SELCHANGE) if !b.filling => {
                        let mut buffer = vec![0u16; 1024];
                        // SAFETY: choices are far shorter than the buffer.
                        let text = unsafe {
                            let combo = GetDlgItem(dialog, VALUE_ID);
                            let at = SendMessageW(combo, CB_GETCURSEL, 0, 0);
                            if at < 0 {
                                return 0;
                            }
                            let len = SendMessageW(
                                combo,
                                CB_GETLBTEXT,
                                at as usize,
                                buffer.as_mut_ptr() as isize,
                            );
                            String::from_utf16_lossy(&buffer[..len.clamp(0, 1023) as usize])
                        };
                        take_value(dialog, b, text);
                    }
                    (CLEAR_ID, _) => {
                        for setting in &mut b.settings {
                            setting.value = None;
                        }
                        fill(b);
                    }
                    (IDOK, _) => {
                        let values: Vec<Option<String>> =
                            b.settings.iter().map(|s| s.value.clone()).collect();
                        if let Err(e) = (b.check)(&values) {
                            let (text, caption) = (wide(&e), wide(&b.title));
                            // SAFETY: both strings are NUL-terminated.
                            unsafe {
                                MessageBoxW(dialog, text.as_ptr(), caption.as_ptr(), MB_ICONWARNING)
                            };
                            return 1;
                        }
                        // SAFETY: ends this modal dialog.
                        unsafe { EndDialog(dialog, IDOK as isize) };
                    }
                    (IDCANCEL, _) => {
                        // SAFETY: ends this modal dialog.
                        unsafe { EndDialog(dialog, IDCANCEL as isize) };
                    }
                    _ => return 0,
                }
                1
            }
            _ => 0,
        }
    })
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: Hwnd, name: *mut u16, size: u32) -> u32;
}

/// The path of this DLL.
pub fn module_path() -> Option<std::path::PathBuf> {
    let mut module: Hwnd = std::ptr::null_mut();
    let mut name = vec![0u16; 32 * 1024];
    // SAFETY: with FROM_ADDRESS, the name is an address inside this module;
    // the buffer is as long as the size passed.
    let length = unsafe {
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            module_path as *const u16,
            &mut module,
        ) == 0
        {
            return None;
        }
        GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) as usize
    };
    (length > 0 && length < name.len()).then(|| String::from_utf16_lossy(&name[..length]).into())
}

/// A tool of Windows 10 and later (`curl.exe`, `tar.exe`), from System32
/// rather than the `PATH`, run without a console window.
fn system_tool(name: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut command =
        std::process::Command::new(std::path::Path::new(&root).join("System32").join(name));
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// GETs `url` with Windows' `curl.exe`. Errors start with "downloading".
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    curl(&["-fsSL", "--max-time", "300"], url)
}

/// The response headers of `url`, redirects not followed.
pub fn head(url: &str) -> Result<Vec<u8>, String> {
    curl(&["-fsSI", "--max-time", "60"], url)
}

fn curl(args: &[&str], url: &str) -> Result<Vec<u8>, String> {
    let output = system_tool("curl.exe")
        .args(args)
        .args(["-A", "vfl-npp", url])
        .output()
        .map_err(|e| format!("downloading {url}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "downloading {url}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

/// `vfl_npp/vfl_npp.dll` out of a release zip, with Windows' `tar.exe`.
pub fn extract_dll(zip: &[u8]) -> Result<Vec<u8>, String> {
    let dir = std::env::temp_dir().join(format!("vfl_npp-update-{}", std::process::id()));
    let result = (|| {
        // Not `create_dir_all`: never a folder someone else made beforehand.
        std::fs::create_dir(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        let file = dir.join("vfl_npp.zip");
        std::fs::write(&file, zip).map_err(|e| e.to_string())?;
        let status = system_tool("tar.exe")
            .arg("-xf")
            .arg(&file)
            .arg("-C")
            .arg(&dir)
            .arg("vfl_npp/vfl_npp.dll")
            .status()
            .map_err(|e| format!("running tar: {e}"))?;
        if !status.success() {
            return Err("the release zip has no vfl_npp/vfl_npp.dll".to_string());
        }
        std::fs::read(dir.join("vfl_npp").join("vfl_npp.dll")).map_err(|e| e.to_string())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Runs System32's `tool` with `parameters` as an administrator, hidden,
/// once Windows' permission prompt is accepted. False when it was not.
pub fn run_as_admin(owner: Hwnd, tool: &str, parameters: &str) -> bool {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let file = wide(&format!("{root}\\System32\\{tool}"));
    let parameters = wide(parameters);
    let operation = wide("runas");
    // SAFETY: the strings are NUL-terminated and live across the call.
    let result = unsafe {
        ShellExecuteW(
            owner,
            operation.as_ptr(),
            file.as_ptr(),
            parameters.as_ptr(),
            std::ptr::null(),
            0, // SW_HIDE
        )
    };
    // Values above 32 mean success; a declined prompt is ERROR_CANCELLED.
    result as usize > 32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{LATEST, asset, latest_version};

    /// Windows' own curl.exe and tar.exe read the real latest release as
    /// the plugin does (CI runs it on Windows, where it needs the network).
    #[test]
    fn update_from_github() {
        let headers = String::from_utf8(head(LATEST).unwrap()).unwrap();
        let version = latest_version(&headers).unwrap_or_else(|| panic!("{headers}"));
        let zip = download(&format!(
            "https://github.com/thewenneur/vhdl-fmt-lint/releases/download/v{version}/{}",
            asset(&version)
        ))
        .unwrap();
        let dll = extract_dll(&zip).unwrap();
        assert!(dll.starts_with(b"MZ"), "not a DLL");
    }
}
