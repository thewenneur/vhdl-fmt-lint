//! The **Design hierarchy** panel: the instantiation tree of the project in
//! a tree view docked in Notepad++, like its Function List.
//!
//! The tree is asked for on the worker's thread, only while the panel is
//! open: when it opens, after a save and when another HDL file comes to
//! the front. A hidden panel costs nothing. Double-click (or Enter) goes to
//! the instance; the right-click menu goes to the entity or architecture,
//! sets the node as the top, or generates a testbench for it. Nodes keep
//! their expanded state across refreshes. Each project has its own tree:
//! the panel shows the project of the file in front, named in its title,
//! and keeps each project's top and expanded nodes. The search box above the tree
//! keeps the nodes whose text holds what is typed, with the nodes above
//! and below them; it filters the last tree, so it never asks the engine.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::ptr;

use vfl_lsp::editor::Location;
use vfl_lsp::generate::Kind;

use crate::engine::HierarchyRow;
use crate::icons::Icon;
use crate::plugin::{current_buffer, guard, here, is_hdl, npp};
use crate::win::*;
use crate::worker::Key;

#[derive(Default)]
struct Panel {
    window: Hwnd,
    search: Hwnd,
    tree: Hwnd,
    visible: bool,
    /// The menu entry that shows the panel.
    item: usize,
    cmd_id: usize,
    /// The project root of the tree on screen; `None` for an unsaved buffer.
    project: Option<PathBuf>,
    /// The top set from the menu for each project, as `library.name`.
    tops: HashMap<Option<PathBuf>, String>,
    /// The expanded nodes of the other projects' trees.
    other_expanded: HashMap<Option<PathBuf>, HashMap<String, bool>>,
    /// The text after the panel's name in its title, which Notepad++ reads
    /// from this buffer; fixed size so the pointer never moves.
    title: Box<[u16]>,
    /// The row selected to follow the caret.
    followed: Option<usize>,
    /// The buffer and caret last seen.
    caret: Option<(usize, usize)>,
    /// The last tree from the engine, and why it is empty.
    all: Vec<HierarchyRow>,
    message: Option<String>,
    /// The search the tree on screen shows; empty for the whole tree.
    shown_query: String,
    /// Whether each node of the whole tree was expanded, by key, kept
    /// while a search shows part of it.
    expanded: HashMap<String, bool>,
    /// The rows on screen, by the item's `lParam` - 1.
    rows: Vec<HierarchyRow>,
    /// Each row's key and tree item.
    items: Vec<(String, TreeItem)>,
}

thread_local! {
    static PANEL: RefCell<Panel> = RefCell::new(Panel {
        window: ptr::null_mut(),
        search: ptr::null_mut(),
        tree: ptr::null_mut(),
        ..Panel::default()
    });
}

fn with<T>(f: impl FnOnce(&mut Panel) -> T) -> T {
    PANEL.with(|p| f(&mut p.borrow_mut()))
}

fn wide_static(text: &str) -> *const u16 {
    // Notepad++ keeps the pointers for the life of the panel.
    Box::leak(wide(text).into_boxed_slice()).as_ptr()
}

/// The menu command: shows the panel, or hides it.
pub(crate) fn toggle(item: usize, cmd_id: usize) {
    let (window, visible) = with(|p| (p.window, p.visible));
    if window.is_null() {
        create(item, cmd_id);
    } else if visible {
        send(npp(), NPPM_DMMHIDE, 0, window as isize);
        set_visible(false);
    } else {
        send(npp(), NPPM_DMMSHOW, 0, window as isize);
        set_visible(true);
        refresh();
    }
}

/// How long the caret must rest before the tree follows it.
const FOLLOW_DELAY_MS: u32 = 150;
const FOLLOW_TIMER: usize = 1;
/// How long typing in the search box must pause before the tree is
/// filtered.
const SEARCH_DELAY_MS: u32 = 150;
const SEARCH_TIMER: usize = 2;

/// The view was updated: if the caret moved and the panel is open, the
/// tree follows it shortly.
pub(crate) fn caret_moved(sci: Hwnd) {
    let now = (current_buffer(), crate::plugin::caret(sci));
    let (window, visible) = with(|p| {
        let moved = p.caret != Some(now);
        p.caret = Some(now);
        (p.window, p.visible && moved)
    });
    if visible {
        // SAFETY: a timer on our own window; setting it again restarts it.
        unsafe { SetTimer(window, FOLLOW_TIMER, FOLLOW_DELAY_MS, None) };
    }
}

/// Selects the node of the caret, expanding the nodes above it and
/// scrolling to it: the instance whose statement holds the caret, else the
/// entity or architecture it is in. Reads the rows on screen only, so it
/// never asks the engine.
fn follow() {
    let here = here();
    let Some(path) = here.path() else {
        return;
    };
    let offset = here.offset();
    let found = with(|p| {
        let index = crate::engine::row_at(&p.rows, path, offset)?;
        if p.followed == Some(index) {
            return None;
        }
        let before = p.followed.replace(index).map(|i| p.items[i].1);
        Some((p.tree, before, p.items[index].1))
    });
    if let Some((tree, before, item)) = found {
        // Bold too: the selection of a tree without focus can be faint.
        if let Some(before) = before {
            set_bold(tree, before, false);
        }
        set_bold(tree, item, true);
        send(tree, TVM_SELECTITEM, TVGN_CARET, item);
        send(tree, TVM_ENSUREVISIBLE, 0, item);
    }
}

fn set_bold(tree: Hwnd, item: TreeItem, bold: bool) {
    let mut tv = TvItem {
        mask: TVIF_STATE,
        item,
        state: if bold { TVIS_BOLD } else { 0 },
        state_mask: TVIS_BOLD,
        text: ptr::null_mut(),
        text_max: 0,
        image: 0,
        selected_image: 0,
        children: 0,
        param: 0,
    };
    send(tree, TVM_SETITEMW, 0, &mut tv as *mut TvItem as isize);
}

fn create(item: usize, cmd_id: usize) {
    let (window, search, tree) = tree_window("vfl_npp_hierarchy", npp(), on_message);
    with(|p| {
        p.window = window;
        p.search = search;
        p.tree = tree;
        p.item = item;
        p.cmd_id = cmd_id;
    });
    let title = with(|p| {
        p.title = vec![0; 260].into_boxed_slice();
        p.title.as_ptr()
    });
    let mut data = DockData {
        client: window,
        name: wide_static("Design hierarchy"),
        dlg_id: item as i32,
        mask: DOCK_RIGHT | DOCK_ADD_INFO,
        icon: ptr::null_mut(),
        add_info: title,
        float_rect: [0; 4],
        prev_cont: -1,
        module_name: wide_static("vfl_npp.dll"),
    };
    // Shows the panel.
    send(
        npp(),
        NPPM_DMMREGASDCKDLG,
        0,
        &mut data as *mut DockData as isize,
    );
    send(
        npp(),
        NPPM_DARKMODESUBCLASSANDTHEME,
        DARK_MODE_INIT,
        window as isize,
    );
    let size = scaled(window, 16);
    let pixels: Vec<u32> = Icon::ALL
        .iter()
        .flat_map(|&icon| crate::icons::pixels(icon, size))
        .collect();
    let images = image_list(size, Icon::ALL.len(), &pixels);
    // The tree keeps the list for the life of Notepad++.
    send(tree, TVM_SETIMAGELIST, 0, images as isize);
    set_visible(true);
    refresh();
}

fn set_visible(visible: bool) {
    let cmd_id = with(|p| {
        p.visible = visible;
        p.cmd_id
    });
    send(npp(), NPPM_SETMENUITEMCHECK, cmd_id, visible as isize);
}

/// Notepad++ switched between light and dark mode.
pub(crate) fn dark_mode_changed() {
    let window = with(|p| p.window);
    if !window.is_null() {
        send(
            npp(),
            NPPM_DARKMODESUBCLASSANDTHEME,
            DARK_MODE_CHANGE,
            window as isize,
        );
    }
}

/// A file was saved or came to the front: asks for the tree again if the
/// panel is open and the file is VHDL or Verilog.
pub(crate) fn file_changed(id: usize) {
    if with(|p| p.visible) && id == current_buffer() && is_hdl(id) {
        refresh();
    }
}

fn refresh() {
    let tops = with(|p| p.tops.clone());
    here().ask(
        Key::Hierarchy,
        move |engine, path, buffer, _| {
            let project = crate::engine::Engine::project_of(path);
            let top = tops.get(&project).cloned();
            let tree = engine.hierarchy(path, &buffer.text, top);
            let message = tree.message.clone();
            (project, crate::engine::hierarchy_rows(&tree), message)
        },
        // Not `is_current`: the tree does not depend on the caret or edits.
        |_, (project, rows, message)| show(project, rows, message),
    );
}

/// Names the project in the panel's title: "Design hierarchy - name".
fn set_title(project: &Option<PathBuf>) {
    let name = project
        .as_ref()
        .and_then(|dir| dir.file_name())
        .map_or(String::new(), |name| name.to_string_lossy().into_owned());
    let window = with(|p| {
        let len = p.title.len();
        if len == 0 {
            return None;
        }
        let text: Vec<u16> = name.encode_utf16().take(len - 1).collect();
        p.title[..text.len()].copy_from_slice(&text);
        p.title[text.len()] = 0;
        Some(p.window)
    });
    if let Some(window) = window {
        send(npp(), NPPM_DMMUPDATEDISPINFO, 0, window as isize);
    }
}

/// Each row's key: the labels from its top down, to keep expanded nodes
/// expanded.
fn keys(rows: &[HierarchyRow]) -> Vec<String> {
    let mut path: Vec<&str> = Vec::new();
    rows.iter()
        .map(|row| {
            path.truncate(row.depth);
            path.push(&row.label);
            path.join("\n")
        })
        .collect()
}

fn insert(tree: Hwnd, parent: TreeItem, text: &str, param: isize, icon: Option<Icon>) -> TreeItem {
    // A message has no icon: an index past the list draws none.
    let image = icon.map_or(Icon::ALL.len(), Icon::index) as i32;
    let mut text = wide(text);
    let mut insert = TvInsertStruct {
        parent,
        insert_after: TVI_LAST,
        item: TvItem {
            mask: TVIF_TEXT | TVIF_PARAM | TVIF_IMAGE | TVIF_SELECTEDIMAGE,
            item: 0,
            state: 0,
            state_mask: 0,
            text: text.as_mut_ptr(),
            text_max: 0,
            image,
            selected_image: image,
            children: 0,
            param,
        },
    };
    send(
        tree,
        TVM_INSERTITEMW,
        0,
        &mut insert as *mut TvInsertStruct as isize,
    )
}

/// A new tree from the engine, of the project at `project`.
fn show(project: Option<PathBuf>, rows: Vec<HierarchyRow>, message: Option<String>) {
    let switched = with(|p| p.project != project);
    if switched {
        // Keeps the expanded nodes of the tree going away for its project.
        capture_expanded();
        with(|p| {
            let old = std::mem::replace(&mut p.project, project.clone());
            let expanded = p.other_expanded.remove(&project).unwrap_or_default();
            let leaving = std::mem::replace(&mut p.expanded, expanded);
            p.other_expanded.insert(old, leaving);
            // The items on screen are the old project's.
            p.items.clear();
        });
        set_title(&project);
    }
    with(|p| {
        p.all = rows;
        p.message = message;
    });
    render();
}

/// Reads which nodes of the whole tree on screen are expanded, kept until
/// it shows again (a search shows part of it).
fn capture_expanded() {
    let (tree, items, searching) = with(|p| (p.tree, p.items.clone(), !p.shown_query.is_empty()));
    if tree.is_null() || searching || items.is_empty() {
        return;
    }
    let expanded: HashMap<String, bool> = items
        .into_iter()
        .map(|(key, item)| {
            let state = send(
                tree,
                TVM_GETITEMSTATE,
                item as usize,
                TVIS_EXPANDED as isize,
            );
            (key, state as usize & TVIS_EXPANDED != 0)
        })
        .collect();
    with(|p| p.expanded = expanded);
}

/// Puts the last tree on screen, filtered by the search box.
fn render() {
    let (tree, search) = with(|p| (p.tree, p.search));
    if tree.is_null() {
        return;
    }
    let query = window_text(search).trim().to_string();
    capture_expanded();
    let (rows, leads, was_expanded, message) = with(|p| {
        let (rows, leads): (Vec<HierarchyRow>, Vec<bool>) = if query.is_empty() {
            (p.all.clone(), Vec::new())
        } else {
            crate::engine::search_rows(&p.all, &query)
                .into_iter()
                .map(|(i, lead)| (p.all[i].clone(), lead))
                .unzip()
        };
        let message = if query.is_empty() || p.all.is_empty() {
            p.message.clone()
        } else {
            Some(format!("Nothing matches \"{query}\"."))
        };
        (rows, leads, p.expanded.clone(), message)
    });
    send(tree, WM_SETREDRAW, 0, 0);
    send(tree, TVM_DELETEITEM, 0, TVI_ROOT);
    let keys = keys(&rows);
    let mut parents: Vec<TreeItem> = Vec::new();
    let mut items = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        parents.truncate(row.depth);
        let parent = parents.last().copied().unwrap_or(TVI_ROOT);
        let item = insert(tree, parent, &row.label, i as isize + 1, Some(row.icon));
        parents.push(item);
        items.push(item);
    }
    // Expanded after the children are in; new nodes show the first level,
    // and a search the nodes above its matches.
    for (i, ((row, key), &item)) in rows.iter().zip(&keys).zip(&items).enumerate() {
        let expand = match leads.get(i) {
            Some(&lead) => lead,
            None => *was_expanded.get(key).unwrap_or(&(row.depth == 0)),
        };
        if expand {
            send(tree, TVM_EXPAND, TVE_EXPAND, item);
        }
    }
    if rows.is_empty() {
        let text = message.unwrap_or_else(|| "No entity or module in this project.".into());
        insert(tree, TVI_ROOT, &text, 0, None);
    }
    send(tree, WM_SETREDRAW, 1, 0);
    // SAFETY: repainting our own window.
    unsafe { InvalidateRect(tree, ptr::null(), 1) };
    with(|p| {
        p.followed = None;
        p.shown_query = query;
        p.rows = rows;
        p.items = keys.into_iter().zip(items).collect();
    });
    follow();
}

/// The row of a tree item.
fn row_of(tree: Hwnd, item: TreeItem) -> Option<HierarchyRow> {
    if item == 0 {
        return None;
    }
    let mut tv = TvItem {
        mask: TVIF_PARAM,
        item,
        state: 0,
        state_mask: 0,
        text: ptr::null_mut(),
        text_max: 0,
        image: 0,
        selected_image: 0,
        children: 0,
        param: 0,
    };
    send(tree, TVM_GETITEMW, 0, &mut tv as *mut TvItem as isize);
    let index = usize::try_from(tv.param).ok()?.checked_sub(1)?;
    with(|p| p.rows.get(index).cloned())
}

fn selected(tree: Hwnd) -> TreeItem {
    send(tree, TVM_GETNEXTITEM, TVGN_CARET, 0)
}

fn go(location: &Option<Location>) {
    if let Some(location) = location {
        crate::tools::open_location(location, true);
        let (sci, _) = crate::plugin::current_scintilla();
        send(sci, SCI_GRABFOCUS, 0, 0);
    }
}

const GO_INSTANCE: usize = 1;
const GO_ENTITY: usize = 2;
const GO_ARCHITECTURE: usize = 3;
const SET_TOP: usize = 4;
const ALL_TOPS: usize = 5;
const TESTBENCH: usize = 6;
const REFRESH: usize = 7;

/// The right-click menu, at `point` on screen or at the mouse.
fn context_menu(window: Hwnd, tree: Hwnd, point: Option<[i32; 2]>) {
    let mut screen = [0i32; 2];
    match point {
        Some(p) => {
            screen = p;
            let mut hit = TvHitTestInfo {
                point: p,
                flags: 0,
                item: 0,
            };
            // SAFETY: converting a point of our own tree.
            unsafe { ScreenToClient(tree, &mut hit.point) };
            let item = send(
                tree,
                TVM_HITTEST,
                0,
                &mut hit as *mut TvHitTestInfo as isize,
            );
            if item != 0 {
                send(tree, TVM_SELECTITEM, TVGN_CARET, item);
            }
        }
        // SAFETY: writes a POINT.
        None => unsafe {
            GetCursorPos(&mut screen);
        },
    }
    let row = row_of(tree, selected(tree));
    let has_top = with(|p| p.tops.contains_key(&p.project));
    let r = row.as_ref();
    let module = r.is_some_and(|r| r.module);
    let entries: [(usize, &str, bool); 9] = [
        (
            GO_INSTANCE,
            "Go to instance",
            r.is_some_and(|r| r.place.is_some()),
        ),
        (
            GO_ENTITY,
            if module {
                "Go to module"
            } else {
                "Go to entity"
            },
            r.is_some_and(|r| r.entity.is_some()),
        ),
        (
            GO_ARCHITECTURE,
            "Go to architecture",
            r.is_some_and(|r| r.architecture.is_some()),
        ),
        (0, "", false),
        (SET_TOP, "Set as top", r.is_some_and(|r| r.unit.is_some())),
        (ALL_TOPS, "Show all tops", has_top),
        (0, "", false),
        (
            TESTBENCH,
            "Generate testbench",
            r.is_some_and(|r| r.unit.is_some()),
        ),
        (REFRESH, "Refresh", true),
    ];
    // SAFETY: a menu we create, show and destroy here, with NUL-terminated
    // texts that live across the calls.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        for (id, text, enabled) in entries {
            let text = wide(text);
            if id == 0 {
                AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
            } else {
                let flags = if enabled {
                    MF_STRING
                } else {
                    MF_STRING | MF_GRAYED
                };
                AppendMenuW(menu, flags, id, text.as_ptr());
            }
        }
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            screen[0],
            screen[1],
            0,
            window,
            ptr::null(),
        );
        DestroyMenu(menu);
        chosen as usize
    };
    match (chosen, row) {
        (GO_INSTANCE, Some(row)) => go(&row.place),
        (GO_ENTITY, Some(row)) => go(&row.entity),
        (GO_ARCHITECTURE, Some(row)) => go(&row.architecture),
        (SET_TOP, Some(row)) => {
            with(|p| {
                if let Some(unit) = row.unit {
                    p.tops.insert(p.project.clone(), unit);
                }
            });
            refresh();
        }
        (ALL_TOPS, _) => {
            with(|p| p.tops.remove(&p.project));
            refresh();
        }
        (
            TESTBENCH,
            Some(HierarchyRow {
                unit: Some(unit), ..
            }),
        ) => crate::tools::generate_from(Kind::Testbench, &unit),
        (REFRESH, _) => refresh(),

        _ => {}
    }
}

unsafe extern "system" fn on_message(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    match msg {
        WM_SIZE => {
            let (search, tree) = with(|p| (p.search, p.tree));
            let (width, height) = ((lparam & 0xFFFF) as i32, ((lparam >> 16) & 0xFFFF) as i32);
            let top = scaled(hwnd, 22) as i32;
            // SAFETY: placing our own search box and tree.
            unsafe {
                MoveWindow(search, 0, 0, width, top, 1);
                MoveWindow(tree, 0, top, width, (height - top).max(0), 1);
            }
            return 0;
        }
        WM_COMMAND if wparam >> 16 == EN_CHANGE => {
            // SAFETY: a timer on our own window; setting it again restarts it.
            unsafe { SetTimer(hwnd, SEARCH_TIMER, SEARCH_DELAY_MS, None) };
            return 0;
        }
        WM_TIMER if wparam == SEARCH_TIMER => {
            // SAFETY: stopping our own timer.
            unsafe { KillTimer(hwnd, SEARCH_TIMER) };
            guard(render);
            return 0;
        }
        WM_NOTIFY if lparam != 0 => {
            // SAFETY: WM_NOTIFY passes an NMHDR.
            let header = unsafe { &*(lparam as *const NotifyHeader) };
            let tree = with(|p| p.tree);
            if header.code & 0xFFFF == DMN_CLOSE && header.hwnd_from != tree {
                guard(|| set_visible(false));
                return 0;
            }
            if header.hwnd_from == tree {
                match header.code {
                    NM_DBLCLK => guard(|| {
                        if let Some(row) = row_of(tree, selected(tree)) {
                            go(&row.place);
                        }
                    }),
                    TVN_KEYDOWN => {
                        // SAFETY: TVN_KEYDOWN passes an NMTVKEYDOWN.
                        let key = unsafe { &*(lparam as *const TvKeyDown) }.key;
                        if key == VK_RETURN {
                            guard(|| {
                                if let Some(row) = row_of(tree, selected(tree)) {
                                    go(&row.place);
                                }
                            });
                        }
                    }
                    _ => {}
                }
            }
            return 0;
        }
        WM_TIMER if wparam == FOLLOW_TIMER => {
            // SAFETY: stopping our own timer.
            unsafe { KillTimer(hwnd, FOLLOW_TIMER) };
            guard(follow);
            return 0;
        }
        WM_CONTEXTMENU => {
            let tree = with(|p| p.tree);
            // From the keyboard, lParam is -1.
            let point = (lparam != -1).then_some([
                (lparam & 0xFFFF) as i16 as i32,
                ((lparam >> 16) & 0xFFFF) as i16 as i32,
            ]);
            guard(|| context_menu(hwnd, tree, point));
            return 0;
        }
        _ => {}
    }
    // SAFETY: the default handling of a message to our window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
