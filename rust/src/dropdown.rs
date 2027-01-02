//! The dropdowns of a page in Chrome, Edge and the apps made from them, on Windows. Its list is in the
//! dropdown itself or anywhere in the page, and only there while it is open. One question to Windows
//! tells what came up, where reading the page again takes seconds.
use crate::{
    rows::{self, Came, Dropdown},
    windows::{Apartment, CLOSED, Choice, beside::id_of, eyes},
};
use ::windows::{
    Win32::{
        Foundation::{HWND, POINT},
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx},
            Variant::VARIANT,
        },
        UI::Accessibility::*,
    },
    core::BSTR,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// What can be chosen: its identity, what it says, whether it is in a menu.
struct Item {
    id: Vec<i32>,
    says: String,
    menu: bool,
    element: IUIAutomationElement,
}
struct Page {
    ui: IUIAutomation,
    root: IUIAutomationElement,
    options: IUIAutomationCondition,
    words: IUIAutomationCacheRequest,
}
impl Page {
    fn new(wid: usize) -> Result<Self> {
        unsafe {
            let ui = eyes()?;
            let root = ui.ElementFromHandle(HWND(wid as *mut _))?;
            let kinds = [
                UIA_ListItemControlTypeId,
                UIA_MenuItemControlTypeId,
                UIA_TreeItemControlTypeId,
                // One of several in a menu, and one that is ticked there.
                UIA_RadioButtonControlTypeId,
                UIA_CheckBoxControlTypeId,
            ];
            let options = Self::any(&ui, &kinds)?;
            let words = ui.CreateCacheRequest()?;
            for p in [
                UIA_NamePropertyId,
                UIA_ControlTypePropertyId,
                UIA_AutomationIdPropertyId,
            ] {
                words.AddProperty(p)?;
            }
            Ok(Self {
                ui,
                root,
                options,
                words,
            })
        }
    }
    fn any(ui: &IUIAutomation, kinds: &[UIA_CONTROLTYPE_ID]) -> Result<IUIAutomationCondition> {
        let is = |k: &UIA_CONTROLTYPE_ID| unsafe {
            ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(k.0))
        };
        let mut all = is(&kinds[0])?;
        for k in &kinds[1..] {
            all = unsafe { ui.CreateOrCondition(&all, &is(k)?) }?;
        }
        Ok(all)
    }
    fn all(
        &self,
        of: &IUIAutomationElement,
        what: &IUIAutomationCondition,
    ) -> Result<Vec<IUIAutomationElement>> {
        unsafe {
            let all = of.FindAllBuildCache(TreeScope_Descendants, what, &self.words)?;
            (0..all.Length()?).map(|i| Ok(all.GetElement(i)?)).collect()
        }
    }
    /// The one that was read, when there are as many like it now as there were then.
    fn find(&self, at: &Dropdown) -> Result<IUIAutomationElement> {
        unsafe {
            let kinds: &[_] = match at.boxed {
                true => &[UIA_ComboBoxControlTypeId],
                false => &[
                    UIA_ButtonControlTypeId,
                    UIA_SplitButtonControlTypeId,
                    UIA_MenuItemControlTypeId,
                ],
            };
            let mut what = Self::any(&self.ui, kinds)?;
            let mut and = |property, value: VARIANT| -> Result<()> {
                let more = self.ui.CreatePropertyCondition(property, &value)?;
                what = self.ui.CreateAndCondition(&what, &more)?;
                Ok(())
            };
            if !at.boxed {
                and(
                    UIA_IsExpandCollapsePatternAvailablePropertyId,
                    VARIANT::from(true),
                )?;
            }
            if !at.id.is_empty() {
                let id = VARIANT::from(BSTR::from(at.id.as_str()));
                and(UIA_AutomationIdPropertyId, id)?;
            }
            let mut like = self.all(&self.root, &what)?;
            like.retain(|e| {
                let name = e.CachedName().map(|n| squash(&n.to_string()));
                let name = name.unwrap_or_default();
                let same_id = e.CachedAutomationId().is_ok_and(|i| i == at.id.as_str());
                same_id && (name == at.name || !at.id.is_empty() && at.name.is_empty())
            });
            ensure!(
                like.len() == at.of,
                "There are {} of these now, and there were {}",
                like.len(),
                at.of
            );
            let Some(bounds) = at.bounds else {
                return Ok(like.swap_remove(at.place));
            };
            like.retain(|e| {
                e.CurrentBoundingRectangle().is_ok_and(|r| {
                    let now = [r.left, r.top, r.right - r.left, r.bottom - r.top];
                    let same = |(a, b): (i32, &f64)| (f64::from(a) - b).abs() <= 2.;
                    now.into_iter().zip(&bounds).all(same)
                })
            });
            ensure!(
                like.len() == 1,
                "the page is moving, and there are several of these"
            );
            Ok(like.swap_remove(0))
        }
    }
    fn items(&self, of: &IUIAutomationElement) -> Result<Vec<Item>> {
        let all = self.all(of, &self.options)?;
        let item = |element: IUIAutomationElement| unsafe {
            let says = squash(&element.CachedName().ok()?.to_string());
            let kind = element.CachedControlType().ok()?;
            let list = kind == UIA_ListItemControlTypeId || kind == UIA_TreeItemControlTypeId;
            (!says.is_empty()).then_some(Item {
                id: id_of(&element)?,
                says,
                menu: !list,
                element,
            })
        };
        Ok(all.into_iter().filter_map(item).collect())
    }
    /// A box that is ticked can be in a menu, and anywhere else in the page.
    fn in_a_menu(&self, item: &IUIAutomationElement) -> bool {
        let kind = |e: &IUIAutomationElement| unsafe { e.CurrentControlType().ok() };
        let one_of = |kind: Option<_>, all: &[_]| kind.is_some_and(|k| all.contains(&k));
        let ticked = [UIA_RadioButtonControlTypeId, UIA_CheckBoxControlTypeId];
        if !one_of(kind(item), &ticked) {
            return true;
        }
        let lists = [
            UIA_MenuControlTypeId,
            UIA_ListControlTypeId,
            UIA_MenuBarControlTypeId,
        ];
        let Ok(walker) = (unsafe { self.ui.ControlViewWalker() }) else {
            return false;
        };
        let mut up = item.clone();
        for _ in 0..6 {
            let Ok(next) = (unsafe { walker.GetParentElement(&up) }) else {
                return false;
            };
            if one_of(kind(&next), &lists) {
                return true;
            }
            up = next;
        }
        false
    }
    /// What the dropdown itself says belongs to it.
    fn linked(&self, dropdown: &IUIAutomationElement) -> Vec<Item> {
        let mut out = vec![];
        unsafe {
            let Ok(all) = dropdown.CurrentControllerFor() else {
                return out;
            };
            for i in 0..all.Length().unwrap_or(0).min(8) {
                let of = all.GetElement(i).ok();
                out.extend(of.and_then(|e| self.items(&e).ok()).unwrap_or_default());
            }
        }
        out
    }
    /// How often the page has exactly these words.
    fn told(&self, words: &str) -> usize {
        let count = || unsafe {
            let name = VARIANT::from(BSTR::from(words));
            let name = self.ui.CreatePropertyCondition(UIA_NamePropertyId, &name)?;
            self.root.FindAll(TreeScope_Descendants, &name)?.Length()
        };
        count().unwrap_or(0).max(0) as usize
    }
    /// These words wherever they can be seen in the page.
    ///
    /// Some lists are there twice: to be seen, and nothing says that it is a list, and without a size
    /// for those who cannot see it.
    fn words(&self, says: &str) -> Vec<IUIAutomationElement> {
        let all = || -> Result<Vec<IUIAutomationElement>> {
            unsafe {
                let text = Self::any(&self.ui, &[UIA_TextControlTypeId])?;
                let name = VARIANT::from(BSTR::from(says));
                let name = self.ui.CreatePropertyCondition(UIA_NamePropertyId, &name)?;
                let what = self.ui.CreateAndCondition(&text, &name)?;
                let all = self.all(&self.root, &what)?;
                Ok(all.into_iter().filter(has_size).collect())
            }
        };
        all().unwrap_or_default()
    }
    /// A place on the screen where a click reaches this, when nothing is over it.
    fn place(&self, item: &IUIAutomationElement) -> Option<(i64, i64)> {
        unsafe {
            if let Ok(p) =
                item.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
            {
                let _ = p.ScrollIntoView();
            }
            let (id, walker) = (id_of(item)?, self.ui.RawViewWalker().ok()?);
            let mut before = None;
            // A browser answers with a guess, and has the right answer a moment later. So two answers
            // have to be the same.
            for _ in 0..6 {
                std::thread::sleep(Duration::from_millis(60));
                let r = item.CurrentBoundingRectangle().ok()?;
                let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                let mut there = self.ui.ElementFromPoint(POINT { x, y }).ok();
                let mut reached = None;
                for _ in 0..6 {
                    let Some(one) = there else { break };
                    if id_of(&one).is_some_and(|i| i == id) {
                        reached = (r.right > r.left).then_some((x.into(), y.into()));
                        break;
                    }
                    there = walker.GetParentElement(&one).ok();
                }
                if reached.is_some() && reached == before {
                    return reached;
                }
                before = reached;
            }
            None
        }
    }
    /// What the dropdown says that is chosen.
    fn shows(&self, dropdown: &IUIAutomationElement) -> Result<String> {
        unsafe {
            let value = || {
                let of: IUIAutomationValuePattern =
                    dropdown.GetCurrentPatternAs(UIA_ValuePatternId).ok()?;
                Some(of.CurrentValue().ok()?.to_string())
            };
            let inside = || {
                let text = [UIA_TextControlTypeId];
                let all = self.all(dropdown, &Self::any(&self.ui, &text).ok()?).ok()?;
                let all = all
                    .iter()
                    .filter_map(|e| Some(e.CachedName().ok()?.to_string()));
                Some(all.collect::<Vec<_>>().join(" "))
            };
            let name = dropdown.CurrentName()?.to_string();
            let all = [value(), inside(), Some(name)];
            let mut all = all.into_iter().flatten().map(|s| squash(&s));
            Ok(all.find(|s| !s.is_empty()).unwrap_or_default())
        }
    }
}
fn has(e: &IUIAutomationElement, what: UIA_PROPERTY_ID) -> bool {
    let is = unsafe { e.GetCurrentPropertyValue(what) };
    is.is_ok_and(|v| bool::try_from(&v).unwrap_or(false))
}
fn has_size(e: &IUIAutomationElement) -> bool {
    let r = unsafe { e.CurrentBoundingRectangle() };
    r.is_ok_and(|r| r.right - r.left > 1 && r.bottom - r.top > 1)
}
fn state(e: &IUIAutomationElement) -> Option<ExpandCollapseState> {
    unsafe {
        let p: IUIAutomationExpandCollapsePattern =
            e.GetCurrentPatternAs(UIA_ExpandCollapsePatternId).ok()?;
        p.CurrentExpandCollapseState().ok()
    }
}
/// Whether a page of Chrome's kind has it, and this can choose in it.
pub fn in_page(wid: usize, at: &Dropdown) -> Result<bool> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let one = Page::new(wid)?.find(at)?;
        Ok(one.CurrentFrameworkId()? == "Chrome" && state(&one).is_some())
    }
}
/// What became of a click with the real pointer.
#[derive(Clone, Copy, PartialEq)]
pub enum Clicked {
    Yes,
    /// It can have arrived, and nobody knows.
    Unsure,
    No,
    /// The person was at work just then, and the list may be gone.
    Stop,
}
/// Opens it, chooses, and sees to it that the list is closed again. An error means that nothing was
/// chosen. `click` is the real pointer.
pub fn pick(
    wid: usize,
    at: &Dropdown,
    option: &str,
    go: &dyn Fn() -> bool,
    click: &dyn Fn((i64, i64)) -> Clicked,
) -> Result<Choice> {
    let pause = || std::thread::sleep(Duration::from_millis(70));
    let go = || {
        ensure!(go(), "control was taken back");
        Ok(())
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let page = Page::new(wid)?;
        let dropdown = page.find(at)?;
        // One that is put in its place can have another size.
        let another = Dropdown {
            bounds: None,
            ..at.clone()
        };
        ensure!(dropdown.CurrentIsEnabled()?.as_bool(), "it is disabled");
        ensure!(
            !dropdown.CurrentIsPassword()?.as_bool(),
            "Owner input required. (OWNER_INPUT_REQUIRED)"
        );
        let text: Option<IUIAutomationValuePattern> =
            dropdown.GetCurrentPatternAs(UIA_ValuePatternId).ok();
        let typed_in = has(&dropdown, UIA_IsTextPatternAvailablePropertyId);
        let text =
            text.filter(|p| typed_in && p.CurrentIsReadOnly().is_ok_and(|only| !only.as_bool()));
        // A `select` of the page has its list in it. One that the page draws can be typed in or tells
        // what is chosen in it, and a `select` does neither.
        let own =
            at.boxed && !typed_in && !has(&dropdown, UIA_IsSelectionPatternAvailablePropertyId);
        let was = page.shows(&dropdown)?;
        let said = page.told(option);
        let words = |says: &str| page.words(says).into_iter();
        let old: HashSet<_> = match typed_in {
            true => words(option).filter_map(|e| id_of(&e)).collect(),
            false => HashSet::new(),
        };
        // The same words can be on a button of the page, and only the new ones are meant.
        let words_that_came = |says: &str| {
            let new = |e: &IUIAutomationElement| id_of(e).is_some_and(|i| !old.contains(&i));
            let new = words(says).rfind(new).filter(|_| says == option);
            new.and_then(|one| page.place(&one))
        };
        if let Ok(p) =
            dropdown.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
        {
            let _ = p.ScrollIntoView();
        }
        let door: IUIAutomationExpandCollapsePattern =
            dropdown.GetCurrentPatternAs(UIA_ExpandCollapsePatternId)?;
        let is = |what: ExpandCollapseState| state(&dropdown) == Some(what);
        let mut open = is(ExpandCollapseState_Expanded);
        // It is open already, and does not say which list is its own.
        if open && !own && page.linked(&dropdown).is_empty() {
            go()?;
            let _ = door.Collapse();
            let until = Instant::now() + Duration::from_millis(600);
            while is(ExpandCollapseState_Expanded) && Instant::now() < until {
                pause();
            }
            open = false;
        }
        let before: HashSet<Vec<i32>> = match own {
            true => HashSet::new(),
            false => page.items(&page.root)?.into_iter().map(|i| i.id).collect(),
        };
        let came = || -> Result<Vec<Item>> {
            if own {
                return page.items(&dropdown);
            }
            let linked = page.linked(&dropdown);
            if !linked.is_empty() {
                return Ok(linked);
            }
            let mut all = page.items(&page.root)?;
            all.retain(|i| !before.contains(&i.id));
            Ok(all)
        };
        go()?;
        if text.is_some() {
            let _ = dropdown.SetFocus();
        }
        if !open {
            let opened = door.Expand();
            // One that is typed in can have no list until then.
            if text.is_none() {
                opened.context("it did not open")?;
            }
        }
        let start = Instant::now();
        let (mut since, mut count) = (start, usize::MAX);
        let (mut typed, mut again) = (None, false);
        let (items, one, mut seen_at) = loop {
            pause();
            go()?;
            let items = came().unwrap_or_default();
            let most = Duration::from_secs(8);
            // Complete once it has stopped growing.
            if items.len() != count && start.elapsed() < most {
                (since, count) = (Instant::now(), items.len());
                continue;
            }
            let all = items.iter().enumerate().map(|(i, item)| Came {
                says: item.says.clone(),
                at: i.to_string(),
                menu: item.menu,
            });
            match rows::one_option(&all.collect::<Vec<_>>(), option) {
                Ok(Some(one)) => break (items, Some(one), None),
                Ok(None) => {}
                Err(several) => {
                    let _ = door.Collapse();
                    anyhow::bail!(
                        "it has several like that: {}. Give one of them in full",
                        several.join(", ")
                    )
                }
            }
            // One that fetches its list takes a moment.
            let patience = match (items.is_empty(), typed.is_some()) {
                (_, true) => 1800,
                (true, _) if text.is_none() => 1800,
                _ => 700,
            };
            if since.elapsed() < Duration::from_millis(patience) && start.elapsed() < most {
                continue;
            }
            // Many close as soon as another window comes to the front.
            if items.is_empty() && text.is_none() && !again && is(ExpandCollapseState_Collapsed) {
                again = true;
                let _ = door.Expand();
                (since, count) = (Instant::now(), usize::MAX);
                continue;
            }
            // Only what can be seen is there, and nothing says that it can be clicked.
            if typed_in && let Some(at) = words_that_came(option) {
                break (items, None, Some(at));
            }
            // One that is typed in shows only what fits what is typed.
            if let (Some(text), None) = (&text, &typed) {
                let had = text.CurrentValue()?.to_string();
                if text.SetValue(&BSTR::from(option)).is_ok() {
                    typed = Some(had);
                    (since, count) = (Instant::now(), usize::MAX);
                    continue;
                }
            }
            // What was in it before the search is in it again.
            let back = match (&text, &typed) {
                (Some(text), Some(had)) => text.SetValue(&BSTR::from(had.as_str())).is_ok(),
                _ => true,
            };
            if is(ExpandCollapseState_Expanded) {
                let _ = door.Collapse();
                pause();
            }
            ensure!(!own || !items.is_empty(), CLOSED);
            ensure!(
                back,
                "no option fits, and the words of the search are in it now"
            );
            return Ok(Choice::Missing {
                open: !own && came().is_ok_and(|now| !now.is_empty()),
                has: items.into_iter().map(|i| i.says).collect(),
            });
        };
        let one = one.map(|one| one.at.parse::<usize>()).transpose()?;
        let chosen = one.map(|i| &items[i]);
        let (says, menu) = chosen.map_or((option, false), |c| (c.says.as_str(), c.menu));
        let chosen_says = says.to_owned();
        let mut pressed = false;
        if let Some(c) = chosen {
            ensure!(
                c.element.CurrentIsEnabled()?.as_bool(),
                "this option is disabled"
            );
            ensure!(
                own || page.in_a_menu(&c.element),
                "what came up with these words is not in a list"
            );
            // Its size says nothing of whether it can be seen: a browser gives one to those that have
            // none. The list that can be seen comes up a moment after the one that cannot.
            let until = Instant::now() + Duration::from_millis(1200);
            while typed_in && seen_at.is_none() && Instant::now() < until {
                seen_at = page.place(&c.element);
                // A press takes the keyboard to such an option first. Many close their list as soon as
                // it leaves the box, and the press reaches nothing then. A real click leaves it there.
                if seen_at.is_some() {
                    let stays = c.element.CurrentIsKeyboardFocusable();
                    pressed = stays.is_ok_and(|f| !f.as_bool());
                    break;
                }
                seen_at = words_that_came(says);
                go()?;
            }
        }
        go()?;
        let select = || -> Result<()> {
            let item = &chosen.context("it is not there any more")?.element;
            let p: IUIAutomationSelectionItemPattern =
                item.GetCurrentPatternAs(UIA_SelectionItemPatternId)?;
            Ok(p.Select()?)
        };
        let by_hand = match seen_at {
            Some(at) if !own && !pressed => click(at),
            _ => Clicked::No,
        };
        if by_hand == Clicked::Stop {
            if let (Some(text), Some(had)) = (&text, &typed) {
                let _ = text.SetValue(&BSTR::from(had.as_str()));
            }
            anyhow::bail!(
                "the user of this computer was typing or clicking just then. Try it again in a moment"
            );
        }
        go()?;
        if own {
            // An error may come after the choice was made: what the dropdown shows decides.
            let _ = select();
            // Closed in any case: an open list covers the page. This is also what tells the page.
            let _ = door.Collapse();
        } else if by_hand == Clicked::No {
            // Exactly one click. The default action of an option is two, and the second one can land on
            // another option; to select one that is chosen already is none, and its list stays open.
            let item = chosen.context("something else is over it, so nothing was clicked")?;
            let press: Result<IUIAutomationInvokePattern, _> =
                item.element.GetCurrentPatternAs(UIA_InvokePatternId);
            match press {
                // It can have arrived even so: what the page shows decides.
                Ok(press) => drop(press.Invoke()),
                Err(_) => select().context("the option took no press")?,
            }
        }
        let until = Instant::now() + Duration::from_millis(2500);
        let (mut says, mut shut) = (was.clone(), false);
        while Instant::now() < until {
            pause();
            // The page may have put another one in its place.
            says = page
                .shows(&dropdown)
                .or_else(|_| page.shows(&page.find(&another)?))
                .unwrap_or_default();
            shut = match chosen {
                Some(c) if !own => came().is_ok_and(|now| !now.iter().any(|i| i.id == c.id)),
                _ => !is(ExpandCollapseState_Expanded),
            };
            let selected = |c: &Item| has(&c.element, UIA_SelectionItemIsSelectedPropertyId);
            // The words of the search are in the box, whether the press has arrived or not.
            let search = typed.is_some() && by_hand != Clicked::Yes;
            let seen = shut && !search && rows::like(&says, &chosen_says)
                // It writes what is chosen somewhere beside it.
                || shut && !own && chosen_says == option && page.told(option) > said
                // One that takes several stays open.
                || !shut && !own && chosen.is_some_and(selected);
            if seen {
                return Ok(Choice::Made { seen });
            }
        }
        // It says what it did before, or another one of its options. A menu does something, and its
        // button goes on saying the same.
        let other = says == was || items.iter().any(|i| i.says == says);
        if (shut || by_hand == Clicked::Unsure) && !menu && !says.is_empty() && other {
            return Ok(Choice::Kept {
                says,
                name: chosen_says,
            });
        }
        Ok(Choice::Made { seen: false })
    }
}
