//! Word, Excel and PowerPoint say and take some things only through their own objects. These here are
//! the objects of one very window, never those of the whole program.
use crate::*;
use ::windows::{
    Win32::{
        Foundation::HWND,
        System::{
            Com::{
                COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, DISPATCH_FLAGS,
                DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, IDispatch,
            },
            Ole::DISPID_PROPERTYPUT,
            Variant::VARIANT,
        },
        UI::{
            Accessibility::AccessibleObjectFromWindow,
            WindowsAndMessaging::{GetWindowThreadProcessId, OBJID_NATIVEOM},
        },
    },
    core::{BSTR, GUID, HSTRING, Interface, PCWSTR},
};
use std::mem::ManuallyDrop;

const GET: DISPATCH_FLAGS = DISPATCH_FLAGS(3);

struct Com;
impl Com {
    fn new() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

/// One object, and the name of its program.
struct Office(IDispatch, &'static str);
impl Office {
    /// What this part of a window shows.
    fn shown_by(part: HWND, app: &'static str) -> Result<Self> {
        let mut at = std::ptr::null_mut();
        let kind = OBJID_NATIVEOM.0.cast_unsigned();
        unsafe { AccessibleObjectFromWindow(part, kind, &IDispatch::IID, &mut at) }.context(
            "This document cannot be changed now. If it says Enable Editing, click that",
        )?;
        Ok(Self(unsafe { IDispatch::from_raw(at) }, app))
    }
    fn ask(&self, name: &str, flags: DISPATCH_FLAGS, with: &[VARIANT]) -> Result<VARIANT> {
        system::still_wanted()?;
        self.ask_anyway(name, flags, with)
    }
    fn ask_anyway(&self, name: &str, flags: DISPATCH_FLAGS, with: &[VARIANT]) -> Result<VARIANT> {
        // The language of the person, and English where Office has no other.
        const LANGUAGES: [u32; 2] = [0x400, 0x409];
        const NO_SUCH_LANGUAGE: u32 = 0x8002_8018;
        /// Something is being typed there, or a question is open.
        const BUSY: [u32; 3] = [0x800A_C472, 0x8001_0001, 0x8001_010A];
        let (of, app) = (&self.0, self.1);
        let (wide, none) = (HSTRING::from(name), GUID::zeroed());
        let mut last = anyhow!("{app} gave no answer");
        for language in LANGUAGES {
            let mut id = 0;
            unsafe { of.GetIDsOfNames(&none, &PCWSTR(wide.as_ptr()), 1, language, &mut id) }?;
            // The last one comes first.
            let mut values: Vec<_> = with.iter().rev().cloned().collect();
            let mut put = DISPID_PROPERTYPUT;
            let puts = flags == DISPATCH_PROPERTYPUT;
            let params = DISPPARAMS {
                rgvarg: values.as_mut_ptr(),
                rgdispidNamedArgs: if puts { &mut put } else { std::ptr::null_mut() },
                cArgs: values.len() as u32,
                cNamedArgs: u32::from(puts),
            };
            let (mut out, mut why) = (VARIANT::default(), EXCEPINFO::default());
            let done = unsafe {
                let (out, why) = (Some(&raw mut out), Some(&raw mut why));
                of.Invoke(id, &none, language, flags, &params, out, why, None)
            };
            let Err(e) = done else { return Ok(out) };
            let code = [e.code().0.cast_unsigned(), why.scode.cast_unsigned()];
            // They are ours to free.
            let [said, ..] = unsafe {
                [
                    ManuallyDrop::take(&mut why.bstrDescription),
                    ManuallyDrop::take(&mut why.bstrSource),
                    ManuallyDrop::take(&mut why.bstrHelpFile),
                ]
            }
            .map(|s| s.to_string());
            last = if code.iter().any(|c| BUSY.contains(c)) {
                anyhow!(
                    "{} or {app} asks something. Press return or escape first",
                    match app {
                        "Excel" => "A cell is being typed into",
                        _ => "It is busy",
                    }
                )
            } else if said.trim().is_empty() {
                anyhow!("{app} refused it ({:#x})", code[0])
            } else {
                anyhow!("{app} says: {}", said.trim())
            };
            if code[0] != NO_SUCH_LANGUAGE {
                break;
            }
        }
        Err(last)
    }
    fn with(&self, name: &str, with: &[VARIANT]) -> Result<Self> {
        let got = IDispatch::try_from(&self.ask(name, GET, with)?);
        Ok(Self(
            got.with_context(|| format!("{} gave no answer", self.1))?,
            self.1,
        ))
    }
    /// From one to the next, as in `Shapes.Title`.
    fn at(&self, path: &str) -> Result<Self> {
        let mut now = Self(self.0.clone(), self.1);
        for name in path.split('.') {
            now = now.with(name, &[])?;
        }
        Ok(now)
    }
    fn item(&self, n: i32) -> Result<Self> {
        self.with("Item", &[n.into()])
    }
    fn says(&self, name: &str) -> Result<String> {
        Ok(BSTR::try_from(&self.ask(name, GET, &[])?)
            .map(|s| s.to_string())
            .unwrap_or_default())
    }
    fn number(&self, name: &str) -> Result<i32> {
        i32::try_from(&self.ask(name, GET, &[])?)
            .with_context(|| format!("{} gave no number", self.1))
    }
    fn is(&self, name: &str) -> bool {
        self.number(name).is_ok_and(|n| n != 0)
    }
    fn put(&self, name: &str, what: impl Into<VARIANT>) -> Result<()> {
        self.ask(name, DISPATCH_PROPERTYPUT, &[what.into()])?;
        Ok(())
    }
    fn act(&self, name: &str, with: &[VARIANT]) -> Result<()> {
        self.ask(name, GET, with)?;
        Ok(())
    }
}

/// The sheet that an Excel window shows. `read` is what it was called when its cells were read.
fn sheet(wid: usize, read: &[String]) -> Result<Office> {
    let grid = windows::inside(wid, "EXCEL7").context("No sheet is open in this window")?;
    let sheet = Office::shown_by(grid, "Excel")?.at("ActiveSheet")?;
    let name = sheet.says("Name")?;
    let mut all = vec![];
    if read.iter().any(|r| r.contains(&name)) {
        let sheets = sheet.at("Parent.Sheets")?;
        for n in 1..=sheets.number("Count")? {
            all.push(sheets.item(n)?.says("Name")?);
        }
    }
    ensure!(
        read.is_empty() || read.iter().any(|r| rows::sheet_is(r, &name, &all)),
        "The sheet \"{name}\" is open now, not the one that was read. Read the window again"
    );
    Ok(sheet)
}
/// A click on a cell, without the pointer and with the window where it is.
pub fn excel_pick(wid: usize, read: &[String], cell: &str) -> Result<()> {
    let _com = Com::new()?;
    let pick = || {
        let cell = sheet(wid, read)?.with("Range", &[cell.into()])?;
        cell.act("Select", &[])
    };
    pick().map_err(|e| anyhow!("{e}. Nothing was clicked."))
}
/// Writes into cells of the sheet that an Excel window shows, as if they were typed there. A write
/// through accessibility is no way: Excel takes it, says the new value, and the sheet stays empty.
/// So this goes through Excel's own objects. Then the cell `next` is chosen, as return does: true if
/// it is.
pub fn excel_fill(
    wid: usize,
    read: &[String],
    cells: &[(String, String)],
    next: Option<&str>,
    go: &dyn Fn() -> bool,
) -> Result<bool> {
    let _com = Com::new()?;
    let sheet = sheet(wid, read).map_err(|e| anyhow!("{e}. Nothing was typed."))?;
    let one = |name: &str, text: &str| -> Result<()> {
        let cell = sheet.with("Range", &[name.into()])?;
        // A formula is given in English, as everywhere on the web, and else as it is typed here. An
        // older Excel has no Formula2, which fills the cells below with what a formula gives.
        let ways: &[&str] = match text.starts_with('=') {
            true => &["Formula2", "Formula", "Formula2Local", "FormulaLocal"],
            false => &["FormulaLocal"],
        };
        let mut done = Ok(());
        for way in ways {
            done = cell.put(way, text);
            if done.is_ok() {
                break;
            }
        }
        if let Err(e) = done {
            ensure!(!text.starts_with('='), "{e}. Look at the formula again");
            return Err(e);
        }
        ensure!(
            text.trim().is_empty() || !cell.says("FormulaLocal")?.is_empty(),
            "Excel did not keep it"
        );
        Ok(())
    };
    let fill = || {
        for (n, (name, text)) in cells.iter().enumerate() {
            let before = match n {
                0 => "Nothing was typed.".into(),
                _ => format!("The {n} cells before it are filled."),
            };
            ensure!(go(), "Access paused or ended. {before}");
            one(name, text).map_err(|e| anyhow!("{name} was not filled. {e}. {before}"))?;
        }
        Ok(())
    };
    let filled = fill();
    // Until Excel draws them anew, it can tell everybody who reads the sheet that they are empty.
    if let Ok(excel) = sheet.at("Application")
        && excel.is("ScreenUpdating")
    {
        for on in [false, true] {
            // Never left switched off, whoever still waits.
            let _ = excel.ask_anyway("ScreenUpdating", DISPATCH_PROPERTYPUT, &[on.into()]);
        }
    }
    filled?;
    let choose = |name: &str| sheet.with("Range", &[name.into()])?.act("Select", &[]);
    Ok(next.is_some_and(|name| choose(name).is_ok()))
}

/// Types where the cursor is in a text of Word, or in a mail of Outlook, which writes with Word. Each
/// line is a paragraph, and nothing in it becomes a list or another word.
pub fn word_type(part: HWND, text: &str) -> Result<()> {
    let _com = Com::new()?;
    let text = text.replace('\n', "\r");
    let window = Office::shown_by(part, "Word")?;
    window.at("Selection")?.act("TypeText", &[text[..].into()])
}

/// The tables of a document, by their rows and columns, as far as each row of them has as many.
pub fn word_tables(wid: usize) -> Result<Vec<(usize, usize)>> {
    let _com = Com::new()?;
    let part = windows::inside(wid, "_WwG").context("No document is open there")?;
    let tables = Office::shown_by(part, "Word")?.at("Document.Tables")?;
    let mut all = vec![];
    for n in 1..=tables.number("Count")?.min(50) {
        let table = tables.item(n)?;
        let of = |name: &str| table.at(name).and_then(|all| all.number("Count"));
        let (true, Ok(rows), Ok(columns)) = (table.is("Uniform"), of("Rows"), of("Columns")) else {
            break;
        };
        all.push((usize::try_from(rows)?, usize::try_from(columns)?));
    }
    Ok(all)
}
/// A text with tabs, where the cursor is in a document of Word. In a table they lead from cell to
/// cell and new lines to the next row, which is added when there is none. Gives how many cells were
/// filled, and none for a text that is in no table. With `end` it goes behind all that is there.
pub fn word_tabs(
    wid: usize,
    text: &str,
    end: bool,
    go: &dyn Fn() -> bool,
) -> Result<Option<usize>> {
    const IN_TABLE: i32 = 12;
    const STORY: i32 = 6;
    let _com = Com::new()?;
    let part = windows::inside(wid, "_WwG").context("No document is open there")?;
    let window = Office::shown_by(part, "Word")?;
    let cursor = window.at("Selection")?;
    if end {
        cursor.act("EndKey", &[STORY.into()])?;
    }
    let inside = i32::try_from(&cursor.ask("Information", GET, &[IN_TABLE.into()])?)?;
    // All of a document can be chosen with a table in it: that is replaced, and no table is filled.
    let in_one = || -> Result<bool> {
        let table = cursor.at("Tables")?.item(1)?.at("Range")?;
        Ok(cursor.number("Start")? >= table.number("Start")?
            && cursor.number("End")? <= table.number("End")?)
    };
    if inside == 0 || !in_one()? {
        let text = text.replace('\n', "\r");
        return cursor.act("TypeText", &[text[..].into()]).map(|()| None);
    }
    ensure!(
        !text.trim().is_empty(),
        "There are only tabs in this text, so nothing was typed. To go to the next cell press tab"
    );
    let (table, first) = (cursor.at("Tables")?.item(1)?, cursor.at("Cells")?.item(1)?);
    let (row, column) = (first.number("RowIndex")?, first.number("ColumnIndex")?);
    let lines: Vec<Vec<&str>> = text
        .trim_end_matches('\n')
        .split('\n')
        .map(|l| l.split('\t').collect())
        .collect();
    let wide = lines.iter().map(Vec::len).max().unwrap_or(0);
    let most = table.at("Columns")?.number("Count")?;
    ensure!(
        column + i32::try_from(wide)? - 1 <= most,
        "This table has {most} columns and the cursor is in column {column}, so {wide} do not fit"
    );
    let rows = table.at("Rows")?;
    let (mut done, mut last) = (0, None);
    for (at, line) in (row..).zip(&lines) {
        ensure!(go(), "Stopped after {done} cells");
        while rows.number("Count")? < at {
            rows.act("Add", &[])?;
        }
        for (at_column, words) in (column..).zip(line).filter(|(_, words)| !words.is_empty()) {
            ensure!(go(), "Stopped after {done} cells");
            let cell = table.with("Cell", &[at.into(), at_column.into()])?;
            cell.at("Range")?.put("Text", *words)?;
            (done, last) = (done + 1, Some(cell));
        }
    }
    // What is typed next goes on behind the last of them.
    if let Some(cell) = last {
        let words = cell.at("Range")?;
        words.act("MoveEnd", &[1.into(), (-1).into()])?;
        words.act("Select", &[])?;
        window.at("Selection")?.act("Collapse", &[0.into()])?;
    }
    Ok(Some(done))
}

/// What PowerPoint ends a line with, as a new line.
fn lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace(['\r', '\u{b}'], "\n")
}
fn deck(wid: usize) -> Result<Office> {
    let part = windows::inside(wid, "mdiClass").context("No presentation is open there")?;
    Office::shown_by(part, "PowerPoint")
}
const NOTES: i32 = -1;
/// A slide by its number for life, a shape on it, and a row and a column of a table.
type Spot = [i32; 4];
/// What can be seen of a presentation: its slides, and all that is on the one that is shown. Each
/// part that can be used has its `spot`. Other programs are not told any of it.
pub fn slides(wid: usize) -> Result<V> {
    const SLIDES: i32 = 40;
    let _com = Com::new()?;
    let window = match deck(wid) {
        Ok(window) => window,
        Err(e) => return show(wid).transpose().unwrap_or(Err(e)),
    };
    let all = window.at("Presentation.Slides")?;
    let count = all.number("Count")?;
    // None, when it shows them all at once.
    let shown = window.at("View.Slide").ok();
    let at = shown.as_ref().and_then(|s| s.number("SlideIndex").ok());
    let mut list = vec![];
    let first = (at.unwrap_or(1) - SLIDES / 2).clamp(1, (count - SLIDES + 1).max(1));
    for n in first..=count.min(first + SLIDES - 1) {
        let slide = all.item(n)?;
        let title = slide.at("Shapes").ok().filter(|s| s.is("HasTitle"));
        let title = title.and_then(|s| s.at("Title.TextFrame.TextRange").ok()?.says("Text").ok());
        let name = match title.as_deref().map(str::trim) {
            None | Some("") => format!("Slide {n}"),
            Some(title) => format!("Slide {n}: {}", lines(title).replace('\n', " ")),
        };
        let states: &[&str] = if at == Some(n) { &["selected"] } else { &[] };
        list.push(json!({"role":"option","name":name,"states":states,"spot":[slide.number("SlideID")?,0,0,0]}));
    }
    let mut parts = vec![];
    if count > 1 {
        parts.push(json!({"role":"list","name":format!("Slides, {count} in all"),"children":list}));
    }
    if let (Some(slide), Some(at)) = (shown, at) {
        let id = slide.number("SlideID")?;
        let picked = || -> Result<Vec<i32>> {
            let shapes = window.at("Selection.ShapeRange")?;
            let each = 1..=shapes.number("Count")?.min(20);
            each.map(|n| shapes.item(n)?.number("Id")).collect()
        };
        let (picked, mut on) = (picked().unwrap_or_default(), vec![]);
        let shapes = slide.at("Shapes")?;
        for n in 1..=shapes.number("Count")?.min(80) {
            shape(&shapes.item(n)?, id, &picked, &mut on)?;
        }
        on.push(
            json!({"role":"textarea","name":"Notes","value":spoken(&slide),"spot":[id,NOTES,0,0]}),
        );
        parts.push(json!({"role":"group","name":format!("Slide {at} of {count}"),"children":on}));
    }
    Ok(json!(parts))
}
/// The same for a window that plays a presentation, to be read only: it is changed in another one.
fn show(wid: usize) -> Result<Option<V>> {
    const OVER: i32 = 5;
    let this = HWND(wid as *mut _);
    if windows::class(this) != "screenClass" {
        return Ok(None);
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(this, Some(&mut pid)) };
    // A show does not tell its window. When there are several, the title says what each one plays.
    let plays = |other: usize| {
        let all = deck(other).ok()?.at("Presentation").ok()?;
        Some((all.says("Name").ok()?, all.at("SlideShowWindow").ok()?, all))
    };
    let all = windows::beside::windows_of(pid).into_iter();
    let mut shows: Vec<_> = all.filter_map(plays).collect();
    shows.dedup_by(|a, b| a.0 == b.0);
    if shows.len() > 1 {
        let title = windows::title(this);
        shows.retain(|(name, ..)| title.contains(name.trim_end_matches(".pptx")));
    }
    if let [(_, window, all)] = &shows[..] {
        let (view, count) = (window.at("View")?, all.at("Slides")?.number("Count")?);
        if view.number("State")? == OVER {
            return Ok(Some(
                json!([{"role":"group","name":format!("After slide {count} of {count}, the show is over")}]),
            ));
        }
        let (slide, mut on) = (view.at("Slide")?, vec![]);
        let shapes = slide.at("Shapes")?;
        for n in 1..=shapes.number("Count")?.min(80) {
            shape(&shapes.item(n)?, 0, &[], &mut on)?;
        }
        on.push(json!({"role":"textarea","name":"Notes","value":spoken(&slide)}));
        let at = slide.number("SlideIndex")?;
        let name = format!("Showing slide {at} of {count}");
        return Ok(Some(json!([{"role":"group","name":name,"children":on}])));
    }
    Ok(None)
}
fn spoken(slide: &Office) -> String {
    if !slide.is("HasNotesPage") {
        return String::new();
    }
    let all = notes(slide).and_then(|n| n.says("Text"));
    lines(&all.unwrap_or_default())
}
fn shape(s: &Office, slide: i32, picked: &[i32], out: &mut Vec<V>) -> Result<()> {
    const GROUP: i32 = 6;
    let (name, id) = (s.says("Name")?, s.number("Id")?);
    if s.number("Type")? == GROUP {
        let all = s.at("GroupItems")?;
        for n in 1..=all.number("Count")?.min(40) {
            shape(&all.item(n)?, slide, picked, out)?;
        }
        return Ok(());
    }
    let states: &[&str] = if picked.contains(&id) {
        &["selected"]
    } else {
        &[]
    };
    let spot = [slide, id, 0, 0];
    if s.is("HasTable") {
        let table = s.at("Table")?;
        let (high, wide) = (table.at("Rows")?, table.at("Columns")?);
        let (high, wide) = (high.number("Count")?, wide.number("Count")?);
        let mut rows = vec![];
        for r in 1..=high.min(300 / wide.max(1)) {
            let mut row = vec![];
            for c in 1..=wide {
                let text = cell(&table, r, c)?.says("Text")?;
                row.push(json!({"role":"textfield","name":format!("{name}, row {r}, column {c}"),"value":lines(&text),"spot":[slide,id,r,c]}));
            }
            rows.push(json!({"role":"row","children":row}));
        }
        out.push(json!({"role":"table","name":name,"states":states,"spot":spot,"children":rows}));
    } else if s.is("HasTextFrame") {
        let text = s.at("TextFrame.TextRange")?.says("Text")?;
        out.push(
            json!({"role":"textarea","name":name,"value":lines(&text),"states":states,"spot":spot}),
        );
    } else {
        let about = s.says("AlternativeText").unwrap_or_default();
        out.push(
            json!({"role":"image","name":name,"description":about,"states":states,"spot":spot}),
        );
    }
    Ok(())
}
fn cell(table: &Office, row: i32, column: i32) -> Result<Office> {
    table
        .with("Cell", &[row.into(), column.into()])?
        .at("Shape.TextFrame.TextRange")
}
/// The text under a slide, for the one who speaks.
fn notes(slide: &Office) -> Result<Office> {
    const BODY: i32 = 2;
    let all = slide.at("NotesPage.Shapes.Placeholders")?;
    for n in 1..=all.number("Count")? {
        let one = all.item(n)?;
        if one.at("PlaceholderFormat")?.number("Type")? == BODY {
            return one.at("TextFrame.TextRange");
        }
    }
    bail!("This slide has no place for notes")
}
fn find(all: &Office, id: i32) -> Result<Option<Office>> {
    for n in 1..=all.number("Count")? {
        let one = all.item(n)?;
        if one.number("Id")? == id {
            return Ok(Some(one));
        }
        if let Ok(inside) = one.at("GroupItems")
            && let Some(one) = find(&inside, id)?
        {
            return Ok(Some(one));
        }
    }
    Ok(None)
}
/// The shape of a spot, or none for a whole slide. Its slide is shown then, as when a person goes
/// there.
fn go_to(window: &Office, [slide, id, ..]: Spot) -> Result<(Office, Option<Office>)> {
    const GONE: &str = "It is not on that slide any more. Read the window again";
    let slide = window
        .at("Presentation.Slides")?
        .with("FindBySlideID", &[slide.into()]);
    let slide = slide.ok().context(GONE)?;
    let at = slide.number("SlideIndex")?;
    let view = window.at("View")?;
    if view.at("Slide").and_then(|s| s.number("SlideIndex")).ok() != Some(at) {
        view.act("GotoSlide", &[at.into()])?;
    }
    let shape = match id {
        0 | NOTES => None,
        id => Some(find(&slide.at("Shapes")?, id)?.context(GONE)?),
    };
    Ok((slide, shape))
}
/// Where a text goes in a box of a slide.
pub enum Goes {
    Instead,
    After,
    /// In the place of these words, which the box has once. The rest stays, with how it looks.
    For(String),
}
/// Writes into a box of a slide.
pub fn slide_fill(wid: usize, spot: Spot, text: &str, goes: &Goes) -> Result<()> {
    let _com = Com::new()?;
    let put = || -> Result<()> {
        let (slide, shape) = go_to(&deck(wid)?, spot)?;
        let range = match (shape, spot) {
            (Some(s), [.., 0, 0]) => s.at("TextFrame.TextRange")?,
            (Some(s), [.., r, c]) => cell(&s.at("Table")?, r, c)?,
            (None, [_, NOTES, ..]) => notes(&slide)?,
            (None, _) => bail!("This is a whole slide, not a box for text"),
        };
        let had = lines(&range.says("Text")?);
        let new = text.replace("\r\n", "\n");
        let put = &new.replace('\n', "\r")[..];
        let is = match goes {
            Goes::Instead => {
                range.put("Text", put)?;
                new
            }
            Goes::After => {
                range.act("InsertAfter", &[put.into()])?;
                had + &new
            }
            Goes::For(words) => {
                let at = match system::only_place(&had, words) {
                    Ok(at) => at,
                    Err(system::Part::Several) => bail!("The box has these words more than once"),
                    Err(_) => bail!("The box does not have these words now"),
                };
                let (mut from, mut to) = (at, at + words.len());
                // A line that goes leaves no empty one behind.
                let (first, last) = (from == 0, to == had.len());
                if new.is_empty() && (first || had[..from].ends_with('\n')) {
                    if had[to..].starts_with('\n') {
                        to += 1;
                    } else if last && !first {
                        from -= 1;
                    }
                }
                let long = |s: &str| i32::try_from(s.encode_utf16().count());
                let place = [
                    (long(&had[..from])? + 1).into(),
                    long(&had[from..to])?.into(),
                ];
                let place = range.with("Characters", &place)?;
                ensure!(
                    lines(&place.says("Text")?) == had[from..to],
                    "PowerPoint did not find these words"
                );
                // An empty text keeps the end of a line, and this takes a space beside some words.
                match new.is_empty() && had[from..to].contains('\n') {
                    true => place.act("Delete", &[])?,
                    false => place.put("Text", put)?,
                }
                format!("{}{new}{}", &had[..from], &had[to..])
            }
        };
        ensure!(
            lines(&range.says("Text")?) == is,
            "PowerPoint did not keep it as it was given. Read the slide again"
        );
        Ok(())
    };
    put().map_err(|e| anyhow!("{e}. Look at the slide before you go on."))
}
/// A click: goes to a slide, or chooses a shape on it, for the buttons above and for keys.
pub fn slide_pick(wid: usize, spot: Spot) -> Result<()> {
    let _com = Com::new()?;
    let pick = || -> Result<()> {
        match (go_to(&deck(wid)?, spot)?.1, spot) {
            (Some(s), [.., 0, 0]) => s.act("Select", &[]),
            (Some(s), [.., r, c]) => {
                let cell = s.at("Table")?.with("Cell", &[r.into(), c.into()])?;
                cell.act("Select", &[])
            }
            (None, [_, NOTES, ..]) => bail!("Write the notes with set-value"),
            (None, _) => Ok(()),
        }
    };
    pick().map_err(|e| anyhow!("{e}. Nothing was clicked."))
}

#[cfg(test)]
#[test]
#[ignore = "needs a new sheet in Excel, the number of its window in ZOOP_WINDOW"]
fn excel_keeps_what_it_is_given() -> Result<()> {
    let wid = std::env::var("ZOOP_WINDOW")?.parse()?;
    let table = "Book\tPrice\nTent, small\t45.17\nStove\t36.94\nTotal\t=SUM(B2:B3)";
    let all: Vec<_> = crate::rows::grid((1, 1, 1), table, 1000)?
        .into_iter()
        .map(|(at, text)| (crate::rows::cell_name(at), text.to_owned()))
        .collect();
    let sheet = ["Sheet Sheet1".to_owned()];
    ensure!(excel_fill(wid, &sheet, &all, Some("D1"), &|| true)?);
    let one = |cell: &str, text: &str| [(cell.to_owned(), text.to_owned())];
    // A formula that gives several, one that is emptied again, and one that cannot be.
    excel_fill(wid, &sheet, &one("C1", "=SQRT(B2:B3)"), None, &|| true)?;
    excel_fill(wid, &sheet, &one("A3", ""), None, &|| true)?;
    let no = excel_fill(wid, &sheet, &one("B1", "=SUM("), None, &|| true).unwrap_err();
    println!("{no}");
    ensure!(no.to_string().starts_with("B1 was not filled."));
    let other = ["Sheet Prices".to_owned()];
    let no = excel_fill(wid, &other, &one("A1", "x"), None, &|| true).unwrap_err();
    println!("{no}");
    ensure!(no.to_string().contains("not the one that was read"));
    Ok(())
}
