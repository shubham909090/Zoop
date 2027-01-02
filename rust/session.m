#import <libproc.h>
#import <Cocoa/Cocoa.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>
#import <IOKit/pwr_mgt/IOPMLib.h>
#import <IOKit/IOKitLib.h>
#import <dlfcn.h>

// Notify Rust synchronously on lock, fast user switch, sleep or display changes.
// Only report the kind of physical event. Never collect keystrokes.
static NSString *zoop_screens(void) {
    NSMutableString *all = [NSMutableString string];
    for (NSScreen *s in NSScreen.screens) [all appendFormat:@"%@ %f\n", NSStringFromRect(s.frame), s.backingScaleFactor];
    return all;
}
void zoop_observe(void (*event)(int)) {
    // A key that is held repeats, as on the other computer that gets it. No row of accents instead.
    [NSUserDefaults.standardUserDefaults registerDefaults:@{@"ApplePressAndHoldEnabled":@NO}];
    void (^stop)(NSNotification *) = ^(NSNotification *note) { (void)note; event(0); };
    [NSDistributedNotificationCenter.defaultCenter addObserverForName:@"com.apple.screenIsLocked" object:nil queue:nil usingBlock:stop];
    for (NSString *name in @[NSWorkspaceWillSleepNotification,NSWorkspaceSessionDidResignActiveNotification,NSWorkspaceScreensDidSleepNotification]) {
        [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:name object:nil queue:nil usingBlock:stop];
    }
    // This also comes when only the Dock got another size, as with every app that opens next to many.
    __block NSString *was = zoop_screens();
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidChangeScreenParametersNotification object:nil queue:nil usingBlock:^(NSNotification *n) {
        (void)n;
        NSString *now = zoop_screens();
        if ([now isEqual:was]) return;
        was = now;
        event(2);
    }];
}
void zoop_keep_awake(int on) {
    static IOPMAssertionID held = 0;
    if (on && !held) {
        IOPMAssertionCreateWithName(kIOPMAssertPreventUserIdleSystemSleep, kIOPMAssertionLevelOn, CFSTR("Zoop: this computer stays available to your other computers"), &held);
    } else if (!on && held) {
        IOPMAssertionRelease(held);
        held = 0;
    }
}
void zoop_keep_lit(double seconds) {
    static IOPMAssertionID held = 0;
    IOPMAssertionID was = held;
    held = 0;
    IOPMAssertionCreateWithDescription(kIOPMAssertPreventUserIdleDisplaySleep, CFSTR("Zoop: somebody works on this computer"), NULL, NULL, NULL, seconds, kIOPMAssertionTimeoutActionRelease, &held);
    if (was) IOPMAssertionRelease(was);
}
int zoop_locked(void) {
    NSDictionary *s = CFBridgingRelease(CGSessionCopyCurrentDictionary());
    // Without a session on the screen another user has it.
    if (!s || ![s[(__bridge NSString *)kCGSessionOnConsoleKey] boolValue]) return 1;
    return [s[@"CGSSessionScreenIsLocked"] boolValue] ? 1 : 0;
}
// Since macOS 27.3 a person can let an app control only some others, and AXIsProcessTrusted says yes
// to that too. The words for "all apps" are looked up, so that this builds and runs on older ones.
static bool zoop_trusted(bool ask) {
    CFStringRef const *target = dlsym(RTLD_DEFAULT, "kAXTrustedCheckOptionTargetBundleIdentifier");
    CFStringRef const *all = dlsym(RTLD_DEFAULT, "kAXTrustedCheckTargetAllApplications");
    NSMutableDictionary *options = [@{(__bridge NSString *)kAXTrustedCheckOptionPrompt: @(ask)} mutableCopy];
    if (target && *target && all && *all) options[(__bridge NSString *)*target] = (__bridge NSString *)*all;
    return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
}
/// 0: no app, 1: only the ones the person chose, 2: all.
int zoop_access(void) { return zoop_trusted(false) ? 2 : AXIsProcessTrusted() ? 1 : 0; }
void zoop_request_access(void) {
    static dispatch_once_t prompt;
    dispatch_once(&prompt, ^{
        if (zoop_access() < 2) zoop_trusted(true);
    });
}
void *zoop_presence(void (*event)(int)) {
    if (!AXIsProcessTrusted()) return NULL;
    id monitor = [NSEvent addGlobalMonitorForEventsMatchingMask:
        NSEventMaskLeftMouseDown|NSEventMaskRightMouseDown|NSEventMaskOtherMouseDown|NSEventMaskScrollWheel|NSEventMaskKeyDown
        handler:^(NSEvent *e) {
        if(e.CGEvent && CGEventGetIntegerValueField(e.CGEvent,kCGEventSourceUnixProcessID)==0) event(1);
    }];
    return (__bridge_retained void *)monitor;
}
void zoop_remove(void *ptr) {
    [NSEvent removeMonitor:(__bridge_transfer id)ptr];
}

int zoop_confirm(const char *text) {
    if (![NSThread isMainThread]) return 0;
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = @"Add Zoop to your agent?";
    alert.informativeText = [NSString stringWithUTF8String:text];
    [alert addButtonWithTitle:@"Cancel"];
    [alert addButtonWithTitle:@"Add Zoop"];
    return alert.runModal == NSAlertSecondButtonReturn;
}

// Refuse ambiguous, protected and modal targets. Never read the focused value.
static id zoop_attr(AXUIElementRef element, CFStringRef name) {
    CFTypeRef result = NULL;
    if (AXUIElementCopyAttributeValue(element, name, &result) != kAXErrorSuccess) return nil;
    return CFBridgingRelease(result);
}
// In this thread: the app that is typed into while the person's stays in front. 0: whatever has the
// keyboard.
static _Thread_local pid_t zoop_behind;
void zoop_at(unsigned int pid) { zoop_behind = (pid_t)pid; }
// What has the cursor in this app, or nil. 0: in the one that is typed into.
static id zoop_cursor_of(pid_t app) {
    if (!app) app = zoop_behind;
    AXUIElementRef from = app ? AXUIElementCreateApplication(app) : AXUIElementCreateSystemWide();
    AXUIElementSetMessagingTimeout(from, 0.4);
    id at = zoop_attr(from,kAXFocusedUIElementAttribute);
    CFRelease(from);
    return at && CFGetTypeID((__bridge CFTypeRef)at)==AXUIElementGetTypeID() ? at : nil;
}
static id zoop_cursor(void) { return zoop_cursor_of(0); }
// Private but stable since 10.x; every window manager (yabai, AltTab, Hammerspoon) uses it.
extern AXError _AXUIElementGetWindow(AXUIElementRef, CGWindowID *);
// Why the last keyboard check refused, in plain words, so a refusal explains itself.
static char zoop_refusal[200];
const char *zoop_type_refusal(void) { return zoop_refusal; }
#define REFUSE(...) do { snprintf(zoop_refusal, sizeof zoop_refusal, __VA_ARGS__); return 0; } while (0)
int zoop_can_type(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        zoop_refusal[0] = 0;
        if (!AXIsProcessTrusted() || !pid || !wid) REFUSE("no Accessibility access");
        id focused = zoop_cursor();
        if (!focused) REFUSE("no focused element");
        AXUIElementRef elem = (__bridge AXUIElementRef)focused;
        pid_t actual = 0;
        if (AXUIElementGetPid(elem,&actual)!=kAXErrorSuccess) REFUSE("focused element has no process");
        NSString *role = zoop_attr(elem,kAXRoleAttribute);
        NSString *sub = zoop_attr(elem,kAXSubroleAttribute);
        if (!role) REFUSE("focused element has no role");
        if ([sub isEqual:@"AXSecureTextField"] || [role isEqual:@"AXSecureTextField"]) REFUSE("focus is in a password field");
        // The focused element's real window. A sheet (Save panel) or popover may report
        // itself, or nothing, as its window: climb parents to the AXWindow.
        id win = zoop_attr(elem,kAXWindowAttribute) ?: focused;
        for (int i = 0; i < 40 && win && CFGetTypeID((__bridge CFTypeRef)win)==AXUIElementGetTypeID() &&
             ![zoop_attr((__bridge AXUIElementRef)win,kAXRoleAttribute) isEqual:(id)kAXWindowRole]; i++)
            win = zoop_attr((__bridge AXUIElementRef)win,kAXParentAttribute);
        // An inline editor (Finder's rename box) hangs off no window: use the window
        // its own app reports as focused. The checks below still pin that window.
        if ((!win || CFGetTypeID((__bridge CFTypeRef)win)!=AXUIElementGetTypeID()) && actual==(pid_t)pid) {
            win = zoop_attr(elem,kAXTopLevelUIElementAttribute);
            if (!win || CFGetTypeID((__bridge CFTypeRef)win)!=AXUIElementGetTypeID() ||
                ![zoop_attr((__bridge AXUIElementRef)win,kAXRoleAttribute) isEqual:(id)kAXWindowRole]) {
                AXUIElementRef app = AXUIElementCreateApplication(actual);
                AXUIElementSetMessagingTimeout(app, 0.4);
                win = zoop_attr(app,kAXFocusedWindowAttribute) ?: zoop_attr(app,kAXMainWindowAttribute);
                CFRelease(app);
            }
        }
        if (!win || CFGetTypeID((__bridge CFTypeRef)win)!=AXUIElementGetTypeID())
            REFUSE("focused %s has no window (pid %s)", role.UTF8String, actual==(pid_t)pid ? "same" : "other");
        AXUIElementRef window = (__bridge AXUIElementRef)win;
        pid_t owner = 0;
        AXUIElementGetPid(window,&owner);
        // Save and Open panels are drawn by a system service inside the app's window:
        // what counts is the window the focus sits in.
        if (owner!=(pid_t)pid) REFUSE("focus is in another app (%s)", actual==(pid_t)pid ? "same element pid" : "other element pid");
        NSString *wsub = zoop_attr(window,kAXSubroleAttribute);
        // Only an explicit dialog or panel of the same app may differ from the target.
        BOOL dialog = [zoop_attr(window,kAXModalAttribute) boolValue] ||
            [wsub isEqual:@"AXDialog"] || [wsub isEqual:@"AXSystemDialog"] || [wsub isEqual:@"AXFloatingWindow"];
        CGWindowID own = 0;
        if (!dialog && (_AXUIElementGetWindow(window,&own)!=kAXErrorSuccess || own!=wid))
            REFUSE("focus is in window w-%u, not w-%u", own, wid);
        // Behind the person's window the keys are sent to this app and nobody else.
        if (zoop_behind==(pid_t)pid) return 1;
        if (NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier!=(pid_t)pid) REFUSE("the app is not in front");
        NSArray *rows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly|kCGWindowListExcludeDesktopElements,kCGNullWindowID));
        for (NSDictionary *item in rows) {
            if ([item[(id)kCGWindowLayer] intValue]!=0) continue;
            if ([item[(id)kCGWindowOwnerPID] unsignedIntValue]==pid) return 1;
            REFUSE("another app's window (%s) is on top", [item[(id)kCGWindowOwnerName] UTF8String] ?: "unknown");
        }
        REFUSE("no window on screen");
    }
}

// One window of an app by its window number, or nil.
static id zoop_window(AXUIElementRef app, unsigned int wid) {
    NSArray *wins = zoop_attr(app,kAXWindowsAttribute);
    if (![wins isKindOfClass:NSArray.class]) return nil;
    for (id w in wins) {
        CGWindowID own = 0;
        if (CFGetTypeID((__bridge CFTypeRef)w)==AXUIElementGetTypeID() &&
            _AXUIElementGetWindow((__bridge AXUIElementRef)w,&own)==kAXErrorSuccess && own==wid) return w;
    }
    return nil;
}

// The accessibility title of one window (Chrome adds its profile there,
// "Page - Google Chrome – Work"). 1 when found.
int zoop_window_title(unsigned int pid, unsigned int wid, char *buffer, size_t capacity) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !pid || !wid || !capacity) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 0.3);
        id w = zoop_window(app, wid);
        CFRelease(app);
        NSString *title = w ? zoop_attr((__bridge AXUIElementRef)w,kAXTitleAttribute) : nil;
        if (![title isKindOfClass:NSString.class]) return 0;
        snprintf(buffer, capacity, "%s", title.UTF8String ?: "");
        return 1;
    }
}

// The titles of all windows of an app, a line "number title" for each.
int zoop_window_titles(unsigned int pid, char *buffer, size_t capacity) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !pid || !capacity) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 0.3);
        NSArray *wins = zoop_attr(app,kAXWindowsAttribute);
        CFRelease(app);
        if (![wins isKindOfClass:NSArray.class]) return 0;
        NSMutableString *all = [NSMutableString string];
        for (id w in wins) {
            CGWindowID own = 0;
            if (CFGetTypeID((__bridge CFTypeRef)w)!=AXUIElementGetTypeID() ||
                _AXUIElementGetWindow((__bridge AXUIElementRef)w,&own)!=kAXErrorSuccess) continue;
            NSString *title = zoop_attr((__bridge AXUIElementRef)w,kAXTitleAttribute);
            if (![title isKindOfClass:NSString.class] || !title.length) continue;
            title = [[title componentsSeparatedByCharactersInSet:NSCharacterSet.newlineCharacterSet] componentsJoinedByString:@" "];
            [all appendFormat:@"%u %@\n", own, title];
        }
        const char *text = all.UTF8String;
        if (!text || strlen(text) >= capacity) return 0;
        strcpy(buffer, text);
        return 1;
    }
}

// Whether a window shows a document that is in a file. 1 yes, 0 no, -1 it does not tell.
int zoop_window_filed(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return -1;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 0.3);
        id w = zoop_window(app, wid);
        CFRelease(app);
        if (!w) return -1;
        CFTypeRef file = NULL;
        AXError error = AXUIElementCopyAttributeValue((__bridge AXUIElementRef)w,kAXDocumentAttribute,&file);
        NSString *path = CFBridgingRelease(file);
        if (error == kAXErrorNoValue || (error == kAXErrorSuccess && !path)) return 0;
        return error == kAXErrorSuccess ? [path isKindOfClass:NSString.class] && path.length : -1;
    }
}

// Chrome, and what is made from it, tells what is on a page only when asked to, and that starts
// two seconds later. 1 when this was the first to ask. It costs the browser work: off again later.
int zoop_ax_ask(unsigned int pid, int on) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !pid) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 0.5);
        id is = zoop_attr(app,CFSTR("AXEnhancedUserInterface"));
        BOOL change = [is isKindOfClass:NSNumber.class] && [is boolValue]!=(on!=0);
        if (change) AXUIElementSetAttributeValue(app,CFSTR("AXEnhancedUserInterface"),on ? kCFBooleanTrue : kCFBooleanFalse);
        CFRelease(app);
        return change;
    }
}
// Save and Open panels, and the box for the path of a folder, are drawn by a process
// of their own, and keys posted to the app itself never reach them. Whether the keyboard focus is in one.
static BOOL zoop_in_panel(void) {
    id at = zoop_cursor();
    for (int i = 0; i < 40 && at && CFGetTypeID((__bridge CFTypeRef)at)==AXUIElementGetTypeID(); i++) {
        id name = zoop_attr((__bridge AXUIElementRef)at,kAXIdentifierAttribute);
        if ([name isEqual:@"save-panel"] || [name isEqual:@"open-panel"] || [name isEqual:@"GoToWindow"]) return YES;
        at = zoop_attr((__bridge AXUIElementRef)at,kAXParentAttribute);
    }
    return NO;
}

static NSArray *zoop_children(AXUIElementRef e) {
    id kids = zoop_attr(e,kAXChildrenAttribute);
    return [kids isKindOfClass:NSArray.class] ? kids : @[];
}
static NSString *zoop_words(AXUIElementRef e, CFStringRef what) {
    id s = zoop_attr(e,what);
    return [s isKindOfClass:NSString.class] ? [s stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet] : @"";
}
// Every control inside with this role and, when it has one, this identifier; else this label.
static void zoop_controls(AXUIElementRef e, NSArray *roles, NSString *ident, NSString *name, int depth, int *left, NSMutableArray *found) {
    if (depth > 30 || --*left < 0) return;
    if ([roles containsObject:zoop_words(e,kAXRoleAttribute)] && [zoop_words(e,kAXIdentifierAttribute) isEqual:ident]) {
        id title = ident.length ? nil : zoop_attr(e,kAXTitleUIElementAttribute);
        NSString *label = title ? zoop_words((__bridge AXUIElementRef)title,kAXValueAttribute) : @"";
        if (ident.length || [name isEqual:zoop_words(e,kAXTitleAttribute)] || [name isEqual:zoop_words(e,kAXDescriptionAttribute)] || [name isEqual:label])
            [found addObject:(__bridge id)e];
    }
    for (id kid in zoop_children(e)) zoop_controls((__bridge AXUIElementRef)kid,roles,ident,name,depth+1,left,found);
}
// Press one control in the panel that hangs on a window, or choose an option of a dropdown there.
// A Save panel is drawn by another process and a Print panel is taller than its window: both are
// out of reach by position, and neither is pressed unless exactly one control fits.
// 1 done, 2 chosen but not seen, 0 no such control, -1 no such option (they are in the buffer).
int zoop_in_sheet(unsigned int pid, unsigned int wid, const char *role, const char *ident, const char *name, const char *option, char *buffer, size_t capacity) {
    @autoreleasepool {
        buffer[0] = 0;
        NSDictionary *kinds = @{@"button":@[@"AXButton"],@"menubutton":@[@"AXMenuButton"],@"combobox":@[@"AXPopUpButton"],@"checkbox":@[@"AXCheckBox"],
            @"radiobutton":@[@"AXRadioButton"],@"disclosure":@[@"AXDisclosureTriangle"]};
        NSArray *roles = kinds[@(role)];
        if (!AXIsProcessTrusted() || !roles || (!*ident && !*name)) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id root = zoop_window(app, wid), sheet = nil;
        CFRelease(app);
        // A panel can have a question of its own on top.
        for (id at = root; at; ) {
            id next = nil;
            for (id kid in zoop_children((__bridge AXUIElementRef)at))
                if ([zoop_words((__bridge AXUIElementRef)kid,kAXRoleAttribute) isEqual:@"AXSheet"]) next = kid;
            at = next;
            if (next) sheet = next;
        }
        if (!sheet) return 0;
        int left = 4000;
        NSMutableArray *found = [NSMutableArray array];
        zoop_controls((__bridge AXUIElementRef)sheet,roles,@(ident),@(name),0,&left,found);
        if (found.count!=1 || left<0) return 0;
        AXUIElementRef e = (__bridge AXUIElementRef)found[0];
        id enabled = zoop_attr(e,kAXEnabledAttribute);
        if (enabled && ![enabled boolValue]) return 0;
        // An open menu keeps its app busy, so no answer to this says nothing.
        AXUIElementSetMessagingTimeout(e, 0.6);
        AXError sent = AXUIElementPerformAction(e,kAXPressAction);
        if (!option) return sent==kAXErrorSuccess || sent==kAXErrorCannotComplete;
        NSString *wanted = [@(option) stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        id menu = nil;
        NSMutableArray *names = [NSMutableArray array];
        NSArray *items = @[];
        for (int i = 0; i < 20 && !items.count; i++) {
            usleep(75000);
            for (id kid in zoop_children(e))
                if ([zoop_words((__bridge AXUIElementRef)kid,kAXRoleAttribute) isEqual:@"AXMenu"]) menu = kid;
            if (menu) items = zoop_children((__bridge AXUIElementRef)menu);
        }
        id exact = nil, near = nil;
        int same = 0;
        for (id item in items) {
            NSString *title = zoop_words((__bridge AXUIElementRef)item,kAXTitleAttribute);
            if (!title.length) continue;
            [names addObject:title];
            if (!exact && [title isEqual:wanted]) exact = item;
            if ([title caseInsensitiveCompare:wanted]==NSOrderedSame) { near = item; same++; }
        }
        id pick = exact ?: same==1 ? near : nil;
        if (!pick) {
            if (menu) AXUIElementPerformAction((__bridge AXUIElementRef)menu,kAXCancelAction);
            snprintf(buffer, capacity, "%s", [names componentsJoinedByString:@", "].UTF8String ?: "");
            return names.count ? -1 : 0;
        }
        NSString *title = zoop_words((__bridge AXUIElementRef)pick,kAXTitleAttribute);
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)pick, 1);
        AXUIElementPerformAction((__bridge AXUIElementRef)pick,kAXPressAction);
        for (int i = 0; i < 12; i++) {
            usleep(100000);
            if ([zoop_words(e,kAXValueAttribute) isEqual:title]) return 1;
        }
        return 2;
    }
}

// Post one short piece of text (at most 20 UTF-16 units) to the keyboard focus
// of one process as a Unicode keyboard event: no key codes, so any layout and
// any character. The caller checks focus before every piece. 0 on failure.
int zoop_type_text(unsigned int pid, const char *utf8) {
    @autoreleasepool {
        NSString *text = [NSString stringWithUTF8String:utf8 ?: ""];
        if (!text || !text.length || text.length > 20 || !pid || !AXIsProcessTrusted()) return 0;
        unichar buf[20];
        [text getCharacters:buf range:NSMakeRange(0, text.length)];
        BOOL panel = zoop_in_panel();
        if (panel && zoop_behind) return 0;
        for (int down = 1; down >= 0; down--) {
            CGEventRef e = CGEventCreateKeyboardEvent(NULL, 0, down);
            if (!e) return 0;
            CGEventKeyboardSetUnicodeString(e, text.length, buf);
            CGEventSetFlags(e, 0);
            if (panel) CGEventPost(kCGSessionEventTap, e); else CGEventPostToPid((pid_t)pid, e);
            CFRelease(e);
        }
        return 1;
    }
}

// The key that types this character without modifiers, on the keyboard in use.
// The layout may only be read on the main thread; the US position otherwise.
static CGKeyCode zoop_key_for(unichar c) {
    static const char us[] = "asdfhgzxcv\0bqweryt123465=97-80]ou[ip\0lj'k;\\,/nm.\0\0`";
    __block int code = -1;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_block_t find = ^{
        TISInputSourceRef source = TISCopyCurrentKeyboardLayoutInputSource();
        CFDataRef data = source ? TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) : NULL;
        for (int k = 0; data && k < 51 && code < 0; k++) {
            UniChar out[4]; UniCharCount n = 0; UInt32 dead = 0;
            if (UCKeyTranslate((const UCKeyboardLayout *)CFDataGetBytePtr(data), k, kUCKeyActionDown, 0, LMGetKbdType(),
                               kUCKeyTranslateNoDeadKeysMask, &dead, 4, &n, out)==noErr && n==1 && out[0]==c) code = k;
        }
        if (source) CFRelease(source);
        dispatch_semaphore_signal(done);
    };
    if (NSThread.isMainThread) find(); else dispatch_async(dispatch_get_main_queue(), find);
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC)) || code < 0)
        for (int k = 0; k < (int)sizeof us - 1; k++) if (us[k]==c) return (CGKeyCode)k;
    return code < 0 ? UINT16_MAX : (CGKeyCode)code;
}
int zoop_front(unsigned int pid) {
    @autoreleasepool { return NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier==(pid_t)pid; }
}
// Whether this app has a menu open: the list of a dropdown or a context menu.
// It takes only real keys, and calls a request to close itself done without closing.
static BOOL zoop_menu_open(unsigned int pid) {
    NSArray *rows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly|kCGWindowListExcludeDesktopElements,kCGNullWindowID));
    for (NSDictionary *item in rows)
        if ([item[(id)kCGWindowOwnerPID] unsignedIntValue]==pid && [item[(id)kCGWindowLayer] intValue]==NSPopUpMenuWindowLevel) return YES;
    return NO;
}
// A person at another computer pressed this. See person.m.
static _Thread_local BOOL zoop_by_hand;
// `to` is the app that gets it. 0: whatever has the keyboard, as from a real one.
static int zoop_send_key(pid_t to, const char *combo) {
    @autoreleasepool {
        NSArray<NSString *> *parts = [[NSString stringWithUTF8String:combo ?: ""] componentsSeparatedByString:@"+"];
        NSDictionary *held = @{@"cmd":@[@55,@(kCGEventFlagMaskCommand)],@"shift":@[@56,@(kCGEventFlagMaskShift)],
            @"ctrl":@[@59,@(kCGEventFlagMaskControl)],@"alt":@[@58,@(kCGEventFlagMaskAlternate)],@"option":@[@58,@(kCGEventFlagMaskAlternate)]};
        NSDictionary *named = @{@"return":@36,@"tab":@48,@"space":@49,@"backspace":@51,@"escape":@53,@"delete":@117,@"home":@115,@"end":@119,
            @"pageup":@116,@"pagedown":@121,@"left":@123,@"right":@124,@"down":@125,@"up":@126,@"f1":@122,@"f2":@120,@"f3":@99,@"f4":@118,
            @"f5":@96,@"f6":@97,@"f7":@98,@"f8":@100,@"f9":@101,@"f10":@109,@"f11":@103,@"f12":@111};
        NSArray<NSString *> *mods = [parts subarrayWithRange:NSMakeRange(0, parts.count-1)];
        for (NSString *m in mods) if (!held[m]) return -1;
        NSString *key = parts.lastObject;
        if (!named[key] && key.length != 1) return -1;
        CGKeyCode code = named[key] ? [named[key] unsignedShortValue] : zoop_key_for([key characterAtIndex:0]);
        if (code == UINT16_MAX) return -1;
        // Every key goes down and comes up again, as on a real keyboard: nothing
        // stays held for what is typed next.
        CGEventSourceRef own = CGEventSourceCreate(kCGEventSourceStatePrivate);
        if (own && zoop_by_hand) CGEventSourceSetUserData(own, 0x5A4F4F50);
        __block CGEventFlags flags = 0;
        void (^send)(CGKeyCode, BOOL, CGEventFlags) = ^(CGKeyCode k, BOOL down, CGEventFlags extra) {
            CGEventRef e = CGEventCreateKeyboardEvent(own, k, down);
            if (!e) return;
            CGEventSetFlags(e, flags | extra);
            if (to) CGEventPostToPid(to, e); else CGEventPost(kCGSessionEventTap, e);
            CFRelease(e);
        };
        for (NSString *m in mods) {
            flags |= [held[m][1] unsignedLongLongValue];
            send([held[m][0] unsignedShortValue], YES, 0);
        }
        // Arrows and the like carry the "function key" mark.
        CGEventFlags extra = code >= 96 && code <= 126 ? kCGEventFlagMaskSecondaryFn : 0;
        send(code, YES, extra);
        send(code, NO, extra);
        for (NSString *m in mods.reverseObjectEnumerator) {
            flags &= ~[held[m][1] unsignedLongLongValue];
            send([held[m][0] unsignedShortValue], NO, 0);
        }
        if (own) CFRelease(own);
        return 1;
    }
}

int zoop_hand_key(const char *combo) {
    if (!AXIsProcessTrusted()) return 0;
    zoop_by_hand = YES;
    int sent = zoop_send_key(0, combo);
    zoop_by_hand = NO;
    return sent == 1;
}
// Send one shortcut ("cmd+shift+g", "return") as the keyboard would, to the Save
// or Open panel or the open menu of the app in front. 0: neither, 1: sent, -1: failed.
int zoop_next_key(unsigned int pid, const char *combo);
int zoop_real_key(unsigned int pid, const char *combo) {
    if (zoop_behind) return zoop_next_key(pid, combo) ? 1 : -1;
    if (!AXIsProcessTrusted() || !(zoop_in_panel() || zoop_menu_open(pid))) return 0;
    return zoop_send_key(0, combo);
}
// One key of many for an app that was just proven to have the keyboard.
int zoop_next_key(unsigned int pid, const char *combo) {
    return pid && AXIsProcessTrusted() && (zoop_behind==(pid_t)pid ? !zoop_in_panel() : zoop_front(pid))
        && zoop_send_key((pid_t)pid, combo)==1;
}
// What has the cursor: 1 a box of one line, 2 one of several, 3 a page, a drawing or a cell of a
// table, 0 anything else.
int zoop_focus_kind(void) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        id focused = zoop_cursor();
        if (!focused) return 0;
        NSString *role = zoop_attr((__bridge AXUIElementRef)focused,kAXRoleAttribute) ?: @"";
        if ([role isEqual:@"AXTextArea"]) return 2;
        if ([@[@"AXTextField",@"AXComboBox",@"AXIncrementor"] containsObject:role]) return 1;
        return [@[@"AXWebArea",@"AXCell",@"AXGrid",@"AXTable",@"AXGroup",@"AXLayoutArea",@"AXLayoutItem",@"AXImage",@"AXScrollArea",
            @"AXApplicationGroup",@"AXUnknown"] containsObject:role] ? 3 : 0;
    }
}

// Where what has the cursor is on the screen.
int zoop_focus_frame(double *box) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        id focused = zoop_cursor();
        if (!focused) return 0;
        CGPoint at; CGSize size;
        id p = zoop_attr((__bridge AXUIElementRef)focused,kAXPositionAttribute), s = zoop_attr((__bridge AXUIElementRef)focused,kAXSizeAttribute);
        if (!p || !s || !AXValueGetValue((__bridge AXValueRef)p,kAXValueTypeCGPoint,&at) ||
            !AXValueGetValue((__bridge AXValueRef)s,kAXValueTypeCGSize,&size)) return 0;
        box[0] = at.x; box[1] = at.y; box[2] = size.width; box[3] = size.height;
        return 1;
    }
}
// The cursor of the text box in use goes behind its last letter. 0 when that could not be done.
int zoop_cursor_end(void) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        id focused = zoop_cursor();
        if (!focused) return 0;
        AXUIElementRef box = (__bridge AXUIElementRef)focused;
        id value = zoop_attr(box,kAXValueAttribute), count = zoop_attr(box,kAXNumberOfCharactersAttribute);
        if (![value isKindOfClass:NSString.class]) return 0;
        CFRange end = CFRangeMake([count isKindOfClass:NSNumber.class] ? [count longValue] : (long)[value length], 0), now = {-1,0};
        AXValueRef range = AXValueCreate(kAXValueTypeCFRange,&end);
        AXError done = AXUIElementSetAttributeValue(box,kAXSelectedTextRangeAttribute,range);
        CFRelease(range);
        if (done != kAXErrorSuccess) return 0;
        usleep(30000);
        id is = zoop_attr(box,kAXSelectedTextRangeAttribute);
        return is && AXValueGetValue((__bridge AXValueRef)is,kAXValueTypeCFRange,&now) && now.location == end.location;
    }
}
// The one place with these words in the text box in use is selected. In a text of names "Ana" is the
// line Ana before it is a part of Anabel. With `with` that takes their place: in the box of this app
// that is where `at` says, also behind other windows. 1 done, 0 not there, -1 there are several,
// -2 this box does not take it.
static BOOL zoop_of_page(AXUIElementRef box) {
    CFArrayRef names = NULL;
    if (AXUIElementCopyAttributeNames(box,&names) != kAXErrorSuccess || !names) return NO;
    NSArray *all = CFBridgingRelease(names);
    return [all containsObject:@"AXDOMIdentifier"] || [all containsObject:@"AXDOMClassList"] || [all containsObject:@"ChromeAXNodeId"];
}
int zoop_part(int pid, const double *at, const char *words, const char *with) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return -2;
        id focused = zoop_cursor_of(pid);
        if (!focused) return -2;
        AXUIElementRef box = (__bridge AXUIElementRef)focused;
        if ([zoop_attr(box,kAXSubroleAttribute) isEqual:(__bridge id)kAXSecureTextFieldSubrole]) return -2;
        // The editor of a page follows only what is typed.
        BOOL page = zoop_of_page(box);
        if (page && with) return -2;
        if (at) {
            CGPoint p; CGSize s;
            id where = zoop_attr(box,kAXPositionAttribute), size = zoop_attr(box,kAXSizeAttribute);
            if (!where || !size || !AXValueGetValue((__bridge AXValueRef)where,kAXValueTypeCGPoint,&p) ||
                !AXValueGetValue((__bridge AXValueRef)size,kAXValueTypeCGSize,&s) ||
                fabs(p.x-at[0])>4 || fabs(p.y-at[1])>4 || fabs(s.width-at[2])>4 || fabs(s.height-at[3])>4) return -2;
        }
        NSString *all = zoop_attr(box,kAXValueAttribute), *part = @(words ?: "");
        if (![all isKindOfClass:NSString.class] || !part.length) return -2;
        NSUInteger found = 0, lines = 0;
        NSRange first = {0,0}, line = {0,0};
        for (NSRange r = [all rangeOfString:part options:NSLiteralSearch]; r.length;) {
            if (!found++) first = r;
            NSRange whole = [all lineRangeForRange:r];
            NSString *own = [[all substringWithRange:whole] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
            if ([own isEqual:part] && !lines++) line = r;
            NSUInteger next = NSMaxRange(r);
            r = [all rangeOfString:part options:NSLiteralSearch range:NSMakeRange(next,all.length-next)];
        }
        if (!found) return 0;
        if (lines != 1 && found != 1) return -1;
        NSRange it = lines == 1 ? line : first;
        // Chrome counts the letters of a rich text without the breaks between its paragraphs. What is
        // selected says whether the place was right.
        NSUInteger breaks = [[all substringToIndex:it.location] componentsSeparatedByString:@"\n"].count - 1;
        // In a rich text the end of a paragraph is also the start of the next one: typing over that
        // makes one of the two. Their last letter is then left for the arrow key.
        BOOL shorter = page && NSMaxRange(it) < all.length && [all characterAtIndex:NSMaxRange(it)] == '\n';
        if (shorter) {
            NSUInteger last = [all rangeOfComposedCharacterSequenceAtIndex:NSMaxRange(it) - 1].location;
            if (last < it.location) return -2;
            it.length = last - it.location;
        }
        NSString *mark = [all substringWithRange:it];
        BOOL there = NO;
        for (int i = 0; i < (breaks ? 2 : 1) && !there; i++) {
            CFRange want = CFRangeMake((CFIndex)(it.location - (i ? breaks : 0)),(CFIndex)it.length);
            AXValueRef range = AXValueCreate(kAXValueTypeCFRange,&want);
            AXError set = AXUIElementSetAttributeValue(box,kAXSelectedTextRangeAttribute,range);
            CFRelease(range);
            if (set != kAXErrorSuccess) return -2;
            for (int wait = 0; wait < 5 && !there; wait++) {
                usleep(30000);
                there = [zoop_attr(box,kAXSelectedTextAttribute) ?: @"" isEqual:mark];
            }
        }
        if (!there) return -2;
        if (!with) return shorter ? 2 : 1;
        if (AXUIElementSetAttributeValue(box,kAXSelectedTextAttribute,(__bridge CFStringRef)@(with)) != kAXErrorSuccess) return -2;
        usleep(30000);
        // Some say yes and do nothing.
        NSString *want_all = [all stringByReplacingCharactersInRange:it withString:@(with)];
        return [zoop_attr(box,kAXValueAttribute) isEqual:want_all] ? 1 : [zoop_attr(box,kAXValueAttribute) isEqual:all] ? -2 : 1;
    }
}
// These words are what is selected in the box in use.
int zoop_part_is(const char *words) {
    @autoreleasepool {
        NSString *part = @(words ?: "");
        for (int wait = 0; wait < 8; wait++) {
            usleep(30000);
            id focused = zoop_cursor();
            if (focused &&
                [zoop_attr((__bridge AXUIElementRef)focused,kAXSelectedTextAttribute) isEqual:part]) return 1;
        }
        return 0;
    }
}
// The focused element, retained (NULL if none), so typing can stop the moment
// focus moves elsewhere. Release with zoop_focus_release.
const void *zoop_focus_mark(void) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return NULL;
        id focused = zoop_cursor();
        if (!focused) return NULL;
        return CFBridgingRetain(focused);
    }
}
int zoop_focus_same(const void *mark) {
    @autoreleasepool {
        if (!mark) return 0;
        id focused = zoop_cursor();
        return focused && CFEqual((__bridge CFTypeRef)focused, (CFTypeRef)mark);
    }
}
// The text box with the cursor has these words in it. Never asked of a password.
int zoop_box_has(const char *words) {
    @autoreleasepool {
        id focused = AXIsProcessTrusted() ? zoop_cursor() : nil;
        if (!focused) return 0;
        AXUIElementRef box = (__bridge AXUIElementRef)focused;
        NSString *part = @(words ?: ""), *role = zoop_attr(box,kAXRoleAttribute);
        if (!part.length || ![@[@"AXTextArea",@"AXTextField",@"AXComboBox"] containsObject:role ?: @""] ||
            [zoop_attr(box,kAXSubroleAttribute) isEqual:@"AXSecureTextField"]) return 0;
        NSString *all = zoop_attr(box,kAXValueAttribute);
        // A page writes some spaces as ones that do not break.
        return [all isKindOfClass:NSString.class] &&
            [[all stringByReplacingOccurrencesOfString:@"\u00a0" withString:@" "] containsString:part];
    }
}
void zoop_focus_release(const void *mark) { if (mark) CFRelease((CFTypeRef)mark); }

// A box for the name of a file opens with the name selected and its ending (".txt") not. What is
// typed goes before that ending. 1 when it is like that now, with the ending in the buffer.
int zoop_kept_ending(char *buffer, size_t capacity) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        id focused = zoop_cursor();
        if (!focused) return 0;
        NSString *value = zoop_attr((__bridge AXUIElementRef)focused,kAXValueAttribute);
        id range = zoop_attr((__bridge AXUIElementRef)focused,kAXSelectedTextRangeAttribute);
        CFRange on = {0,0};
        if (![value isKindOfClass:NSString.class] || !range || CFGetTypeID((__bridge CFTypeRef)range)!=AXValueGetTypeID() ||
            !AXValueGetValue((__bridge AXValueRef)range,kAXValueCFRangeType,&on)) return 0;
        if (on.location!=0 || on.length<1 || (NSUInteger)on.length>=value.length) return 0;
        NSString *rest = [value substringFromIndex:on.length];
        if (![rest hasPrefix:@"."] || rest.length<2 || rest.length>12 ||
            [rest rangeOfCharacterFromSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].location!=NSNotFound) return 0;
        snprintf(buffer, capacity, "%s", rest.UTF8String ?: "");
        return 1;
    }
}

// Another number means another text in the box with the cursor. 0: it does not tell, or has this in it.
uint64_t zoop_box_mark(const char *text) {
    @autoreleasepool {
        id box = AXIsProcessTrusted() ? zoop_cursor() : nil;
        NSString *all = box ? zoop_attr((__bridge AXUIElementRef)box,kAXValueAttribute) : nil, *part = @(text ?: "");
        if (![all isKindOfClass:NSString.class] || (part.length && [all containsString:part])) return 0;
        // The editor of some pages keeps its text elsewhere, and this is always empty.
        if (!all.length && zoop_of_page((__bridge AXUIElementRef)box)) return 0;
        return ((uint64_t)all.length + 1) << 40 ^ (all.hash & 0xffffffffff);
    }
}
// The text selected in the box with the cursor, so that whoever selected it by keys can check.
int zoop_selection(char *buffer, size_t capacity) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        id focused = zoop_cursor();
        if (!focused) return 0;
        AXUIElementRef e = (__bridge AXUIElementRef)focused;
        if ([zoop_attr(e,kAXSubroleAttribute) isEqual:(__bridge id)kAXSecureTextFieldSubrole]) return 0;
        NSString *text = zoop_attr(e,kAXSelectedTextAttribute);
        if (![text isKindOfClass:NSString.class]) return 0;
        if (text.length > 200) text = [[text substringToIndex:200] stringByAppendingString:@"…"];
        snprintf(buffer, capacity, "%s", text.UTF8String ?: "");
        return 1;
    }
}

// The line of a text of several lines that the cursor is in, from 1, and how many there are. 0 when
// it is in no such text, or some of it is selected.
int zoop_cursor_line(char *buffer, size_t capacity, int *of) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        id focused = zoop_cursor();
        if (!focused) return 0;
        AXUIElementRef e = (__bridge AXUIElementRef)focused;
        if ([zoop_attr(e,kAXSubroleAttribute) isEqual:(__bridge id)kAXSecureTextFieldSubrole]) return 0;
        id range = zoop_attr(e,kAXSelectedTextRangeAttribute);
        CFRange at;
        if (!range || CFGetTypeID((__bridge CFTypeRef)range)!=AXValueGetTypeID()
            || !AXValueGetValue((__bridge AXValueRef)range, kAXValueTypeCFRange, &at) || at.length) return 0;
        NSString *text = zoop_attr(e,kAXValueAttribute);
        if (![text isKindOfClass:NSString.class] || text.length > 500000
            || at.location < 0 || (NSUInteger)at.location > text.length) return 0;
        NSArray<NSString *> *lines = [text componentsSeparatedByString:@"\n"];
        NSUInteger end = 0, n = 0;
        while (n < lines.count && end + lines[n].length < (NSUInteger)at.location) end += lines[n++].length + 1;
        if (lines.count < 2 || n >= lines.count) return 0;
        NSString *own = lines[n];
        if (own.length > 80) own = [[own substringToIndex:80] stringByAppendingString:@"…"];
        snprintf(buffer, capacity, "%s", own.UTF8String ?: "");
        // An empty line at the end is only the end of the one before.
        *of = (int)(lines.count - (lines.lastObject.length ? 0 : 1));
        return (int)n + 1;
    }
}

// The labels of the focused text input, never its value (possibly empty); NULL
// when focus is not in a text input. A password field reports "password".
static char zoop_labels[4096];
const char *zoop_focused_input(int of) {
    @autoreleasepool {
        zoop_labels[0] = 0;
        if (!AXIsProcessTrusted()) return NULL;
        // Of one app, which can be behind, or wherever the keyboard is.
        id focused = zoop_cursor_of(of);
        if (!focused) return NULL;
        AXUIElementRef elem = (__bridge AXUIElementRef)focused;
        NSString *role = zoop_attr(elem,kAXRoleAttribute);
        NSString *sub = zoop_attr(elem,kAXSubroleAttribute);
        if ([sub isEqual:@"AXSecureTextField"] || [role isEqual:@"AXSecureTextField"]) {
            snprintf(zoop_labels, sizeof zoop_labels, "password");
            return zoop_labels;
        }
        // One selected cell of Numbers, Pages or Keynote takes what is typed, as a text box does.
        if ([role isEqual:@"AXTable"]) {
            pid_t pid = 0;
            AXUIElementGetPid(elem, &pid);
            NSString *bundle = [NSRunningApplication runningApplicationWithProcessIdentifier:pid].bundleIdentifier;
            id cells = zoop_attr(elem,CFSTR("AXSelectedCells"));
            BOOL one = [cells isKindOfClass:NSArray.class] && [cells count]==1;
            return one && ([bundle hasPrefix:@"com.apple.iWork."] || [@[@"com.apple.Numbers",@"com.apple.Pages",@"com.apple.Keynote"] containsObject:bundle ?: @""]) ? zoop_labels : NULL;
        }
        if (![@[@"AXTextField",@"AXTextArea",@"AXComboBox",@"AXIncrementor"] containsObject:role ?: @""]) return NULL;
        NSMutableArray *labels = [NSMutableArray new];
        for (NSString *name in @[(id)kAXTitleAttribute,(id)kAXPlaceholderValueAttribute,(id)kAXIdentifierAttribute,(id)kAXDescriptionAttribute]) {
            id v = zoop_attr(elem,(__bridge CFStringRef)name);
            // Cap each label, so one long label cannot push a private one out of the buffer.
            if ([v isKindOfClass:NSString.class] && [v length])
                [labels addObject:[v substringWithRange:[v rangeOfComposedCharacterSequencesForRange:NSMakeRange(0, MIN([v length], (NSUInteger)256))]]];
        }
        id title = zoop_attr(elem,kAXTitleUIElementAttribute);
        if (title && CFGetTypeID((__bridge CFTypeRef)title)==AXUIElementGetTypeID()) {
            id v = zoop_attr((__bridge AXUIElementRef)title,kAXValueAttribute) ?: zoop_attr((__bridge AXUIElementRef)title,kAXTitleAttribute);
            if ([v isKindOfClass:NSString.class] && [v length]) [labels addObject:v];
        }
        snprintf(zoop_labels, sizeof zoop_labels, "%s", [[labels componentsJoinedByString:@"\n"] UTF8String] ?: "");
        return zoop_labels;
    }
}

// ---- Working next to the person at this computer, and leaving nothing behind ----

// The app in front: its process, and its name.
int zoop_front_app(char *buffer, size_t capacity) {
    @autoreleasepool {
        NSRunningApplication *app = NSWorkspace.sharedWorkspace.frontmostApplication;
        snprintf(buffer, capacity, "%s", app.localizedName.UTF8String ?: "");
        return app ? app.processIdentifier : 0;
    }
}
// Seconds since a key, a button or the wheel was used last. How long ago, never what.
double zoop_idle(void) {
    double least = 1e9;
    CGEventType kinds[] = {kCGEventKeyDown,kCGEventFlagsChanged,kCGEventLeftMouseDown,kCGEventRightMouseDown,kCGEventOtherMouseDown,
        kCGEventLeftMouseDragged,kCGEventScrollWheel};
    for (size_t i = 0; i < sizeof kinds / sizeof *kinds; i++)
        least = MIN(least, CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kinds[i]));
    return least;
}
// Seconds since anything was touched, also a mouse that only moved. -1 when it is not told.
double zoop_touched(void) {
    static io_service_t hid; static dispatch_once_t once;
    dispatch_once(&once, ^{ hid = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOHIDSystem")); });
    NSNumber *ago = hid ? CFBridgingRelease(IORegistryEntryCreateCFProperty(hid, CFSTR("HIDIdleTime"), kCFAllocatorDefault, 0)) : nil;
    return [ago isKindOfClass:NSNumber.class] ? ago.doubleValue / 1e9 : -1;
}
// Where the pointer is, and back there without a click or a move that an app would notice.
void zoop_pointer(double *x, double *y, int back) {
    if (back) { CGWarpMouseCursorPosition(CGPointMake(*x,*y)); return; }
    CGEventRef e = CGEventCreate(NULL);
    CGPoint at = e ? CGEventGetLocation(e) : CGPointZero;
    if (e) CFRelease(e);
    *x = at.x; *y = at.y;
}
// A drag that was stopped on the way can have left the button down. What it holds goes back to
// where it came from.
void zoop_let_go(double x, double y) {
    if (!CGEventSourceButtonState(kCGEventSourceStateCombinedSessionState,kCGMouseButtonLeft)) return;
    CGEventRef up = CGEventCreateMouseEvent(NULL,kCGEventLeftMouseUp,CGPointMake(x,y),kCGMouseButtonLeft);
    if (!up) return;
    CGEventPost(kCGHIDEventTap,up);
    CFRelease(up);
}
// Seconds since this app was started, or -1.
double zoop_app_age(int pid) {
    @autoreleasepool {
        NSDate *at = [NSRunningApplication runningApplicationWithProcessIdentifier:pid].launchDate;
        // What the system starts itself, like Finder, has none.
        struct proc_bsdinfo own;
        if (!at && proc_pidinfo(pid,PROC_PIDTBSDINFO,0,&own,sizeof own) == (int)sizeof own)
            at = [NSDate dateWithTimeIntervalSince1970:(double)own.pbi_start_tvsec];
        return at ? -at.timeIntervalSinceNow : -1;
    }
}
// Asks an app to quit, as its menu would: it can still ask what to do with unsaved work.
int zoop_app_quit(int pid) {
    @autoreleasepool {
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        return app.activationPolicy == NSApplicationActivationPolicyRegular && !app.terminated && [app terminate];
    }
}
int zoop_app_runs(int pid) {
    @autoreleasepool {
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        return app && !app.terminated;
    }
}
static int zoop_press_part(id window, CFStringRef part) {
    id button = window ? zoop_attr((__bridge AXUIElementRef)window,part) : nil;
    return button && CFGetTypeID((__bridge CFTypeRef)button)==AXUIElementGetTypeID() &&
        AXUIElementPerformAction((__bridge AXUIElementRef)button,kAXPressAction)==kAXErrorSuccess;
}
// Closes one window with its own close button. It needs neither the front nor the pointer.
int zoop_window_close(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 2);
        id w = zoop_window(app, wid);
        CFRelease(app);
        if (zoop_press_part(w, kAXCloseButtonAttribute) || zoop_press_part(w, kAXCancelButtonAttribute)) return 1;
        // Many apps start with an Open panel. It goes with Cancel, and nothing is opened.
        int left = 1500;
        NSMutableArray *cancel = [NSMutableArray new];
        if (w) zoop_controls((__bridge AXUIElementRef)w,@[@"AXButton"],@"CancelButton",@"",0,&left,cancel);
        return cancel.count == 1 && AXUIElementPerformAction((__bridge AXUIElementRef)cancel[0],kAXPressAction)==kAXErrorSuccess;
    }
}
// Has this window a part with that title? 1 a dialog, 2 only advice of the browser itself, 0 none.
// Level by level: they hang close to the window, and its tabs can be many.
static int zoop_has_dialog(AXUIElementRef window, NSString *title) {
    NSArray *level = @[(__bridge id)window];
    for (int depth = 0, left = 400; depth <= 8 && level.count; depth++) {
        NSMutableArray *next = [NSMutableArray new];
        for (id it in level) {
            AXUIElementRef e = (__bridge AXUIElementRef)it;
            if (--left < 0) return 0;
            if ([zoop_words(e,kAXRoleAttribute) isEqual:@"AXWebArea"]) continue;
            NSString *kind = zoop_words(e,kAXSubroleAttribute);
            BOOL advice = [kind hasSuffix:@"Alert"];
            if ((advice || [kind hasSuffix:@"Dialog"]) && ([title isEqual:zoop_words(e,kAXTitleAttribute)] ||
                (advice && [title isEqual:zoop_words(e,kAXDescriptionAttribute)]))) return advice ? 2 : 1;
            [next addObjectsFromArray:zoop_children(e)];
        }
        level = next;
    }
    return 0;
}
// The window that this one hangs on: the page of a message, in a browser. The message does not say
// so itself, but the page has it among its parts.
unsigned int zoop_window_over(unsigned int pid, unsigned int wid, int *advice) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id all = zoop_attr(app,kAXWindowsAttribute), it = zoop_window(app, wid);
        CFRelease(app);
        NSString *title = it ? zoop_words((__bridge AXUIElementRef)it,kAXTitleAttribute) : @"";
        if (!title.length || ![all isKindOfClass:NSArray.class]) return 0;
        for (id w in all) {
            CGWindowID page = 0;
            if ([w isEqual:it] || _AXUIElementGetWindow((__bridge AXUIElementRef)w,&page)!=kAXErrorSuccess) continue;
            int found = zoop_has_dialog((__bridge AXUIElementRef)w,title);
            *advice = found == 2;
            if (found) return page;
        }
        return 0;
    }
}
int zoop_window_there(unsigned int wid) {
    NSArray *all = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionIncludingWindow,wid));
    return all.count > 0;
}
// Private, like the number of a window above, and just as widely used.
extern int CGSMainConnectionID(void);
extern unsigned long long CGSGetActiveSpace(int);
extern CFArrayRef CGSCopySpacesForWindows(int, int, CFArrayRef);
// For a window that is not on screen: nobody can get to see it, as it is on no desktop, or on the
// one that shows now.
int zoop_window_unseen(unsigned int wid) {
    @autoreleasepool {
        int all = CGSMainConnectionID();
        NSArray *spaces = CFBridgingRelease(CGSCopySpacesForWindows(all,7,(__bridge CFArrayRef)@[@(wid)]));
        return spaces && (!spaces.count || [spaces containsObject:@(CGSGetActiveSpace(all))]);
    }
}
unsigned int zoop_newest_window(void) {
    CFArrayRef all = CGWindowListCreate(kCGWindowListOptionAll,kCGNullWindowID);
    if (!all) return 0;
    uintptr_t newest = 0;
    for (CFIndex i = 0; i < CFArrayGetCount(all); i++) newest = MAX(newest,(uintptr_t)CFArrayGetValueAtIndex(all,i));
    CFRelease(all);
    return (unsigned int)newest;
}
// A question hangs in this window, or in one of its own that holds the whole app.
int zoop_window_asks(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid), all = zoop_attr(app,kAXWindowsAttribute);
        CFRelease(app);
        if (!w) return 0;
        id inside = zoop_attr((__bridge AXUIElementRef)w,kAXChildrenAttribute);
        if ([inside isKindOfClass:NSArray.class])
            for (id e in inside) if ([zoop_attr((__bridge AXUIElementRef)e,kAXRoleAttribute) isEqual:(id)kAXSheetRole]) return 1;
        if ([all isKindOfClass:NSArray.class])
            for (id e in all) if (![e isEqual:w] && [zoop_attr((__bridge AXUIElementRef)e,kAXModalAttribute) isEqual:@YES]) return 1;
        return 0;
    }
}
static void zoop_buttons(AXUIElementRef e, int depth, int *left, NSMutableArray *found) {
    if (depth > 6 || --*left < 0) return;
    if ([zoop_words(e,kAXRoleAttribute) isEqual:@"AXButton"]) { [found addObject:(__bridge id)e]; return; }
    for (id kid in zoop_children(e)) zoop_buttons((__bridge AXUIElementRef)kid,depth+1,left,found);
}
// Safari asks before a page with typed text goes, also when all of it was sent. Only for a page
// that was told to close a moment ago, and had no question open before that.
int zoop_leave_page(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        NSString *bundle = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid].bundleIdentifier;
        if (!AXIsProcessTrusted() || ![bundle hasPrefix:@"com.apple.Safari"]) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid), sheet = nil;
        CFRelease(app);
        if (!w) return 0;
        for (id kid in zoop_children((__bridge AXUIElementRef)w))
            if ([zoop_words((__bridge AXUIElementRef)kid,kAXRoleAttribute) isEqual:@"AXSheet"]) sheet = kid;
        if (!sheet) return 0;
        int left = 200;
        NSMutableArray *all = [NSMutableArray array];
        zoop_buttons((__bridge AXUIElementRef)sheet,0,&left,all);
        id no = zoop_attr((__bridge AXUIElementRef)sheet,kAXCancelButtonAttribute);
        if (all.count != 2 || left < 0) return 0;
        NSUInteger stay = no ? [all indexOfObject:no] : [all indexOfObjectPassingTest:^BOOL(id b, __unused NSUInteger i, __unused BOOL *stop) {
            return [zoop_words((__bridge AXUIElementRef)b,kAXTitleAttribute) isEqual:@"Cancel"];
        }];
        return stay != NSNotFound && AXUIElementPerformAction((__bridge AXUIElementRef)all[1 - stay],kAXPressAction)==kAXErrorSuccess;
    }
}
// Answers the question of a window that was told to close with Cancel: it stays, with all its work.
int zoop_stay(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid), all = zoop_attr(app,kAXWindowsAttribute), asks = nil;
        CFRelease(app);
        if (!w) return 0;
        for (id kid in zoop_children((__bridge AXUIElementRef)w))
            if ([zoop_words((__bridge AXUIElementRef)kid,kAXRoleAttribute) isEqual:@"AXSheet"]) asks = kid;
        if (!asks && [all isKindOfClass:NSArray.class])
            for (id e in all) if (![e isEqual:w] && [zoop_attr((__bridge AXUIElementRef)e,kAXModalAttribute) isEqual:@YES]) asks = e;
        if (!asks) return 0;
        id no = zoop_attr((__bridge AXUIElementRef)asks,kAXCancelButtonAttribute);
        if (!no) {
            int left = 200;
            NSMutableArray *buttons = [NSMutableArray array];
            zoop_buttons((__bridge AXUIElementRef)asks,0,&left,buttons);
            for (id b in buttons) if ([zoop_words((__bridge AXUIElementRef)b,kAXTitleAttribute) isEqual:@"Cancel"]) no = b;
        }
        return no && AXUIElementPerformAction((__bridge AXUIElementRef)no,kAXPressAction)==kAXErrorSuccess;
    }
}
// The app that a process belongs to: a browser plays its sound in one of its helpers.
static pid_t zoop_app_of(pid_t pid) {
    static pid_t (*of)(pid_t);
    static dispatch_once_t once;
    dispatch_once(&once, ^{ of = (pid_t (*)(pid_t))dlsym(RTLD_DEFAULT,"responsibility_get_pid_responsible_for_pid"); });
    pid_t app = of ? of(pid) : 0;
    struct proc_bsdinfo own;
    if (app > 1 && app != pid) return app;
    return proc_pidinfo(pid,PROC_PIDTBSDINFO,0,&own,sizeof own) == (int)sizeof own ? (pid_t)own.pbi_ppid : 0;
}
// This app plays a sound or a film, or keeps the computer awake for something long.
int zoop_plays(unsigned int pid) {
    @autoreleasepool {
        CFDictionaryRef found = NULL;
        if (IOPMCopyAssertionsByProcess(&found) != kIOReturnSuccess || !found) return 0;
        NSDictionary *all = CFBridgingRelease(found);
        for (NSNumber *by in all) for (NSDictionary *one in all[by]) {
            NSNumber *of = one[@"AssertionOnBehalfOfPID"] ?: by;
            if (![of isKindOfClass:NSNumber.class]) continue;
            if (of.intValue == (int)pid || zoop_app_of(of.intValue) == (pid_t)pid) return 1;
        }
        return 0;
    }
}
// The window in front fills the screen: a film, a call or a talk, where nobody touches a key.
int zoop_full_screen(void) {
    @autoreleasepool {
        NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
        if (!front || !AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication(front.processIdentifier);
        AXUIElementSetMessagingTimeout(app, 0.3);
        id w = zoop_attr(app,kAXFocusedWindowAttribute);
        CFRelease(app);
        return w && CFGetTypeID((__bridge CFTypeRef)w)==AXUIElementGetTypeID() &&
            [zoop_attr((__bridge AXUIElementRef)w,CFSTR("AXFullScreen")) isEqual:@YES];
    }
}
// A Mac app takes note of a change at the end of an event, and a text written into a box is none:
// until the next event its document counts as unchanged, and closes without asking to save it.
void zoop_event_end(unsigned int pid) {
    CGEventRef e = CGEventCreateKeyboardEvent(NULL, 0, false);
    if (!e) return;
    CGEventSetType(e, kCGEventFlagsChanged);
    CGEventSetFlags(e, 0);
    CGEventPostToPid((pid_t)pid, e);
    CFRelease(e);
}
// Something is open in this app that closes when another app comes to the front: a menu, a
// popover, or the box for the new name of a file.
int zoop_passing(unsigned int pid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        if (zoop_menu_open(pid)) return 1;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 0.4);
        id at = zoop_attr(app,kAXFocusedUIElementAttribute);
        CFRelease(app);
        if (!at || CFGetTypeID((__bridge CFTypeRef)at)!=AXUIElementGetTypeID()) return 0;
        NSString *bundle = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid].bundleIdentifier;
        if ([bundle isEqual:@"com.apple.finder"] && [zoop_attr((__bridge AXUIElementRef)at,kAXRoleAttribute) isEqual:(id)kAXTextFieldRole] &&
            ![zoop_attr((__bridge AXUIElementRef)at,kAXSubroleAttribute) isEqual:(id)kAXSearchFieldSubrole]) return 1;
        for (int i = 0; i < 40 && at && CFGetTypeID((__bridge CFTypeRef)at)==AXUIElementGetTypeID(); i++) {
            id role = zoop_attr((__bridge AXUIElementRef)at,kAXRoleAttribute);
            if ([role isEqual:(id)kAXWindowRole] || [role isEqual:(id)kAXSheetRole] || [role isEqual:(id)kAXApplicationRole]) return 0;
            if ([role isEqual:(id)kAXPopoverRole] || [role isEqual:(id)kAXMenuRole]) return 1;
            id up = zoop_attr((__bridge AXUIElementRef)at,kAXParentAttribute);
            if (!up) return 1;
            at = up;
        }
        return 0;
    }
}

// The tabs of a browser window, each the very element, so that a tab is never taken for another
// one with the same page. The pages themselves are not looked into: sites have tabs of their own.
static id zoop_told(AXUIElementRef e, CFStringRef name, BOOL *cut) {
    CFTypeRef result = NULL;
    AXError error = AXUIElementCopyAttributeValue(e, name, &result);
    if (error == kAXErrorCannotComplete || error == kAXErrorInvalidUIElement) *cut = YES;
    return error == kAXErrorSuccess ? CFBridgingRelease(result) : nil;
}
static void zoop_window_tabs(AXUIElementRef e, int depth, int *left, NSMutableArray *found, BOOL *cut) {
    if (depth > 14 || *cut) return;
    if (--*left < 0) { *cut = YES; return; }
    id role = zoop_told(e,kAXRoleAttribute,cut);
    if ([role isEqual:@"AXWebArea"] || [role isEqual:(id)kAXMenuRole]) return;
    if ([role isEqual:(id)kAXRadioButtonRole] && [zoop_attr(e,kAXSubroleAttribute) isEqual:@"AXTabButton"]) {
        [found addObject:(__bridge id)e];
        return;
    }
    id kids = zoop_told(e,kAXChildrenAttribute,cut);
    if (![kids isKindOfClass:NSArray.class]) return;
    for (id kid in kids) zoop_window_tabs((__bridge AXUIElementRef)kid,depth+1,left,found,cut);
}
// `cut`: an app that is busy did not answer to the end, so there can be more of them.
static NSArray *zoop_tabs_try(id window, int tries, BOOL *cut) {
    for (int i = 1;; i++) {
        NSMutableArray *found = [NSMutableArray new];
        int left = 1500;
        *cut = !window;
        if (window) zoop_window_tabs((__bridge AXUIElementRef)window,0,&left,found,cut);
        if (!*cut || !window || left < 0 || i >= tries) return found;
        usleep(150000);
    }
}
static NSArray *zoop_tabs_of(id window, BOOL *cut) { return zoop_tabs_try(window,3,cut); }
static BOOL zoop_tab_on(id tab) {
    id on = zoop_attr((__bridge AXUIElementRef)tab,kAXValueAttribute);
    return [on isKindOfClass:NSNumber.class] && [on boolValue];
}
static BOOL zoop_holds(NSArray *all, id one) {
    for (id e in all) if (CFEqual((__bridge CFTypeRef)e,(__bridge CFTypeRef)one)) return YES;
    return NO;
}
static NSLock *zoop_tab_lock(void) {
    static NSLock *lock; static dispatch_once_t once;
    dispatch_once(&once, ^{ lock = [NSLock new]; });
    return lock;
}
static NSMutableDictionary<NSNumber *,NSArray *> *zoop_tabs_before;
static NSMutableDictionary<NSNumber *,id> *zoop_tabs_ours;
static NSArray *zoop_app_windows(AXUIElementRef app) {
    NSArray *wins = zoop_attr(app,kAXWindowsAttribute);
    return [wins isKindOfClass:NSArray.class] ? wins : @[];
}
// Remembers which tabs a browser has, before a page is opened in it. A window that does not tell
// of them all is left out: nothing in it can be called new. Safari shows no tab for a single page.
void zoop_tabs_remember(unsigned int pid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        NSMutableArray *all = [NSMutableArray new];
        NSString *bundle = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid].bundleIdentifier;
        BOOL safari = [bundle hasPrefix:@"com.apple.Safari"];
        for (id w in zoop_app_windows(app)) {
            BOOL cut;
            NSArray *tabs = zoop_tabs_of(w,&cut);
            if (cut || (!tabs.count && !safari)) continue;
            [all addObject:w];
            [all addObjectsFromArray:tabs];
        }
        CFRelease(app);
        [zoop_tab_lock() lock];
        if (!zoop_tabs_before) zoop_tabs_before = [NSMutableDictionary new];
        zoop_tabs_before[@(pid)] = all;
        [zoop_tab_lock() unlock];
    }
}
static long zoop_tab_keep(id tab) {
    static long next = 0;
    [zoop_tab_lock() lock];
    if (!zoop_tabs_ours) zoop_tabs_ours = [NSMutableDictionary new];
    long number = ++next;
    zoop_tabs_ours[@(number)] = tab;
    [zoop_tab_lock() unlock];
    return number;
}
// The one tab that came up since then and is the one shown: the number of its window, and a
// number to close it by. -1 when it is not clear which one it is.
long zoop_tab_opened(unsigned int pid, unsigned int *wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return -1;
        [zoop_tab_lock() lock];
        NSArray *before = zoop_tabs_before[@(pid)];
        [zoop_tab_lock() unlock];
        if (!before) return -1;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id tab = nil; long fits = 0;
        for (id w in zoop_app_windows(app)) {
            CGWindowID own = 0;
            // In a new window everything is new, and the window itself is what was opened.
            if (!zoop_holds(before,w) || _AXUIElementGetWindow((__bridge AXUIElementRef)w,&own)!=kAXErrorSuccess) continue;
            BOOL cut;
            for (id t in zoop_tabs_of(w,&cut)) if (zoop_tab_on(t) && !zoop_holds(before,t)) { tab = t; *wid = own; fits++; }
            if (cut) fits = 2;
        }
        CFRelease(app);
        return fits == 1 ? zoop_tab_keep(tab) : -1;
    }
}
// The tab a window shows, when it was opened with it.
long zoop_tab_shown(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return -1;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        BOOL cut;
        for (id t in zoop_tabs_of(w,&cut)) if (zoop_tab_on(t)) return zoop_tab_keep(t);
        return -1;
    }
}
void zoop_tab_forget(long number) {
    [zoop_tab_lock() lock];
    [zoop_tabs_ours removeObjectForKey:@(number)];
    [zoop_tab_lock() unlock];
}
// Closes that very tab in the window it was opened in. 1 closed, 0 it is gone already,
// -1 it is shown now, and only a key can close it, -2 no.
int zoop_tab_close(unsigned int pid, unsigned int wid, long number) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return -2;
        [zoop_tab_lock() lock];
        id tab = zoop_tabs_ours[@(number)];
        [zoop_tab_lock() unlock];
        if (!tab) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        BOOL cut;
        if (!zoop_holds(zoop_tabs_of(w,&cut),tab)) return cut ? -2 : 0;
        for (int round = 0; round < 2; round++) {
            for (id kid in zoop_children((__bridge AXUIElementRef)tab)) {
                AXUIElementRef b = (__bridge AXUIElementRef)kid;
                if (![zoop_attr(b,kAXRoleAttribute) isEqual:(id)kAXButtonRole]) continue;
                // The one on Safari's tabs opens a menu.
                NSString *known = zoop_attr(b,kAXIdentifierAttribute);
                if ([known isKindOfClass:NSString.class] && [known containsString:@"_cluster"]) continue;
                if (AXUIElementPerformAction(b,kAXPressAction)!=kAXErrorSuccess) continue;
                for (int i = 0; i < 15; i++) {
                    usleep(100000);
                    if (!zoop_holds(zoop_tabs_try(w,1,&cut),tab) && !cut) return 1;
                }
                return -2;
            }
            // Only the tab that is shown has a close button in some browsers.
            if (zoop_tab_on(tab)) return -1;
            if (AXUIElementPerformAction((__bridge AXUIElementRef)tab,kAXPressAction)!=kAXErrorSuccess) return -2;
            usleep(300000);
        }
        return zoop_tab_on(tab) ? -1 : -2;
    }
}
// What zoop_tab_ids says for it.
long zoop_tab_id(long number) {
    [zoop_tab_lock() lock];
    id tab = zoop_tabs_ours[@(number)];
    [zoop_tab_lock() unlock];
    return tab ? (long)CFHash((__bridge CFTypeRef)tab) : 0;
}
int zoop_tab_there(unsigned int pid, unsigned int wid, long number) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        [zoop_tab_lock() lock];
        id tab = zoop_tabs_ours[@(number)];
        [zoop_tab_lock() unlock];
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        BOOL cut;
        if (!tab) return 0;
        if (!zoop_holds(zoop_tabs_of(w,&cut),tab)) return cut ? 1 : 0;
        // 2 when it is the one shown.
        return zoop_tab_on(tab) ? 2 : 1;
    }
}
int zoop_tab_title(long number, char *buffer, size_t capacity) {
    @autoreleasepool {
        [zoop_tab_lock() lock];
        id tab = zoop_tabs_ours[@(number)];
        [zoop_tab_lock() unlock];
        NSString *title = tab ? zoop_words((__bridge AXUIElementRef)tab,kAXTitleAttribute) : @"";
        if (tab && !title.length) title = zoop_words((__bridge AXUIElementRef)tab,kAXDescriptionAttribute);
        snprintf(buffer, capacity, "%s", title.UTF8String ?: "");
        return title.length > 0;
    }
}
// The tab with this number among them, to close it by. -1 when it is gone.
long zoop_tab_by(unsigned int pid, unsigned int wid, long hash) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return -1;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        BOOL cut;
        for (id tab in zoop_tabs_of(w,&cut)) if ((long)CFHash((__bridge CFTypeRef)tab) == hash) return zoop_tab_keep(tab);
        return -1;
    }
}
// The name of the app that opens web pages.
// The window of a browser that was used last. A page that is opened goes there.
unsigned int zoop_main_window(unsigned int pid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_attr(app,kAXMainWindowAttribute);
        CFRelease(app);
        CGWindowID own = 0;
        if (w && CFGetTypeID((__bridge CFTypeRef)w)==AXUIElementGetTypeID()) _AXUIElementGetWindow((__bridge AXUIElementRef)w,&own);
        return own;
    }
}
// Makes this window the one its app used last. Nothing comes to the front, and a window that is in
// use stays so: with `always` also when its app is in front. Returns the one that was it before.
unsigned int zoop_lead(unsigned int pid, unsigned int wid, int always) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || (!always && zoop_front(pid))) return 0;
        unsigned int before = zoop_main_window(pid);
        if (!before || before == wid) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        if (!w || AXUIElementSetAttributeValue((__bridge AXUIElementRef)w,kAXMainAttribute,kCFBooleanTrue)!=kAXErrorSuccess) return 0;
        return before;
    }
}
// Goes to an address in this very window of Safari, by its address bar. A page that is opened the
// usual way goes to the window that has it already. The app need not be in front.
// The address bar of Chrome and the browsers made from it, or of Firefox: the first box in the bar
// above the page. Nothing in it says what it is in every language.
static id zoop_address_bar(AXUIElementRef e, BOOL bar, int depth, int *left) {
    if (depth > 14 || --*left < 0) return nil;
    NSString *role = zoop_words(e,kAXRoleAttribute);
    if ([role isEqual:@"AXWebArea"]) return nil;
    if (bar && ([role isEqual:@"AXTextField"] || [role isEqual:@"AXComboBox"])) return (__bridge id)e;
    bar = bar || [role isEqual:@"AXToolbar"];
    for (id kid in zoop_children(e)) {
        id found = zoop_address_bar((__bridge AXUIElementRef)kid,bar,depth+1,left);
        if (found) return found;
    }
    return nil;
}
// 1 it goes there, 2 the address is in the bar with the cursor and waits for return, 0 neither.
int zoop_go_to(unsigned int pid, unsigned int wid, const char *address) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 2);
        id w = zoop_window(app, wid);
        CFRelease(app);
        if (!w) return 0;
        NSMutableArray *found = [NSMutableArray new];
        // The start page of somebody can have more in it than is looked at. The bar is above it.
        NSArray *parts = zoop_children((__bridge AXUIElementRef)w);
        for (int bars = 1; bars >= 0 && !found.count; bars--)
            for (id part in parts) {
                if ([zoop_words((__bridge AXUIElementRef)part,kAXRoleAttribute) isEqual:@"AXToolbar"] != (bars == 1)) continue;
                int left = 600;
                zoop_controls((__bridge AXUIElementRef)part,@[@"AXTextField"],@"WEB_BROWSER_ADDRESS_AND_SEARCH_FIELD",nil,0,&left,found);
            }
        int left = 800;
        id other = found.count ? nil : zoop_address_bar((__bridge AXUIElementRef)w,NO,0,&left);
        if (found.count != 1 && !other) return 0;
        AXUIElementRef bar = (__bridge AXUIElementRef)(other ?: found[0]);
        AXUIElementSetAttributeValue(bar,kAXFocusedAttribute,kCFBooleanTrue);
        NSString *to = [NSString stringWithUTF8String:address ?: ""];
        // Chrome completes what is the beginning of an address it knows, and return takes that one.
        // With a space after it, it is what was meant.
        if (other) to = [to stringByAppendingString:@" "];
        if (AXUIElementSetAttributeValue(bar,kAXValueAttribute,(__bridge CFTypeRef)to)!=kAXErrorSuccess) return 0;
        if (!other) return AXUIElementPerformAction(bar,kAXConfirmAction)==kAXErrorSuccess;
        // Return goes to what has the cursor, and that has to be this bar.
        for (int i = 0; i < 10; i++) {
            if ([zoop_attr(bar,kAXFocusedAttribute) isEqual:@YES]) return 2;
            usleep(30000);
        }
        return 0;
    }
}
// File > New Window, by its shortcut cmd+N, so in any language. The app need not be in front.
// In apps other than browsers cmd+N can also make an event or a note: there it goes by its name.
int zoop_new_window(unsigned int pid, int by_name) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 2);
        id bar = zoop_attr(app,kAXMenuBarAttribute);
        CFRelease(app);
        if (!bar || CFGetTypeID((__bridge CFTypeRef)bar)!=AXUIElementGetTypeID()) return 0;
        NSArray *tops = zoop_children((__bridge AXUIElementRef)bar);
        for (id top in [tops subarrayWithRange:NSMakeRange(0,MIN(tops.count,(NSUInteger)4))])
            for (id menu in zoop_children((__bridge AXUIElementRef)top))
                for (id item in zoop_children((__bridge AXUIElementRef)menu))
                    if ([zoop_attr((__bridge AXUIElementRef)item,kAXMenuItemCmdCharAttribute) isEqual:@"N"] &&
                        [zoop_attr((__bridge AXUIElementRef)item,kAXMenuItemCmdModifiersAttribute) isEqual:@0]) {
                        id name = zoop_attr((__bridge AXUIElementRef)item,kAXTitleAttribute);
                        NSString *own = @"^New( (.* )?(Window|Document|Spreadsheet|Presentation|Workbook)| Window with .*)?(…|\\.{3})?$";
                        if (by_name && !([name isKindOfClass:NSString.class] &&
                            [name rangeOfString:own options:NSRegularExpressionSearch].length)) return 0;
                        return AXUIElementPerformAction((__bridge AXUIElementRef)item,kAXPressAction)==kAXErrorSuccess;
                    }
        return 0;
    }
}
int zoop_default_browser(char *buffer, size_t capacity) {
    @autoreleasepool {
        NSURL *app = [NSWorkspace.sharedWorkspace URLForApplicationToOpenURL:[NSURL URLWithString:@"http://localhost"]];
        NSString *name = app.lastPathComponent.stringByDeletingPathExtension;
        snprintf(buffer, capacity, "%s", name.UTF8String ?: "");
        return name.length > 0;
    }
}
// -1 when they could not all be read.
int zoop_tab_ids(unsigned int pid, unsigned int wid, long *all, size_t most) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return -1;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        size_t n = 0;
        BOOL cut;
        for (id tab in zoop_tabs_of(w,&cut)) {
            if (n == most) return -1;
            all[n++] = (long)CFHash((__bridge CFTypeRef)tab);
        }
        return cut ? -1 : (int)n;
    }
}
static id zoop_web_area(AXUIElementRef e, int depth, int *left) {
    if (depth > 24 || --*left < 0) return nil;
    if ([zoop_attr(e,kAXRoleAttribute) isEqual:@"AXWebArea"]) return (__bridge id)e;
    for (id kid in zoop_children(e)) {
        id found = zoop_web_area((__bridge AXUIElementRef)kid,depth+1,left);
        if (found) return found;
    }
    return nil;
}
// A window with nothing of it on screen: Chrome keeps the page going there, and no longer tells what
// changes on it. A request to the page itself makes it catch up: show what is showing already.
void zoop_ax_wake(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !pid || !wid) return;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 0.3);
        id w = zoop_window(app, wid);
        CFRelease(app);
        int left = 1500;
        id page = w ? zoop_web_area((__bridge AXUIElementRef)w,0,&left) : nil;
        if (!page) return;
        AXUIElementPerformAction((__bridge AXUIElementRef)page,CFSTR("AXScrollToVisible"));
    }
}
// All the text of the page in a window, as it reads from top to bottom. Release with free().
char *zoop_page_text(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return NULL;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 3);
        id w = zoop_window(app, wid);
        CFRelease(app);
        int left = 1500;
        id page = w ? zoop_web_area((__bridge AXUIElementRef)w,0,&left) : nil;
        if (!page) return NULL;
        AXUIElementRef e = (__bridge AXUIElementRef)page;
        AXUIElementSetMessagingTimeout(e, 3);
        CFTypeRef range = NULL, text = NULL;
        AXUIElementCopyParameterizedAttributeValue(e,CFSTR("AXTextMarkerRangeForUIElement"),(__bridge CFTypeRef)page,&range);
        if (range) AXUIElementCopyParameterizedAttributeValue(e,CFSTR("AXStringForTextMarkerRange"),range,&text);
        if (range) CFRelease(range);
        NSString *all = CFBridgingRelease(text);
        return [all isKindOfClass:NSString.class] && all.UTF8String ? strdup(all.UTF8String) : NULL;
    }
}
// The part of the screen where the page of a browser window shows.
int zoop_page_frame(unsigned int pid, unsigned int wid, double *box) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        int left = 1500;
        id e = w ? zoop_web_area((__bridge AXUIElementRef)w,0,&left) : nil;
        if (!e) return 0;
        // A long page goes on above and below what is around it.
        CGRect all = CGRectInfinite;
        for (int up = 0; e && up < 30; up++) {
            CGPoint at; CGSize size;
            id p = zoop_attr((__bridge AXUIElementRef)e,kAXPositionAttribute), s = zoop_attr((__bridge AXUIElementRef)e,kAXSizeAttribute);
            if (p && s && AXValueGetValue((__bridge AXValueRef)p,kAXValueTypeCGPoint,&at) &&
                AXValueGetValue((__bridge AXValueRef)s,kAXValueTypeCGSize,&size) && size.width > 1 && size.height > 1)
                all = CGRectIntersection(all,CGRectMake(at.x,at.y,size.width,size.height));
            if (CFEqual((__bridge CFTypeRef)e,(__bridge CFTypeRef)w)) break;
            e = zoop_attr((__bridge AXUIElementRef)e,kAXParentAttribute);
        }
        if (CGRectIsNull(all) || CGRectIsInfinite(all) || all.size.width < 2 || all.size.height < 2) return 0;
        box[0] = all.origin.x; box[1] = all.origin.y; box[2] = all.size.width; box[3] = all.size.height;
        return 1;
    }
}
// A browser stops telling of its pages once other windows cover it whole. Windows that fill the
// screen end at the Dock, so a strip of this one goes a little further, behind the Dock. 1 done,
// 0 there is no such place, -1 the window does not answer.
int zoop_peek(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !pid || !wid) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        if (!w) return -1;
        AXUIElementRef e = (__bridge AXUIElementRef)w;
        id p = zoop_attr(e,kAXPositionAttribute), s = zoop_attr(e,kAXSizeAttribute);
        CGPoint at;
        CGSize size;
        if (!p || !s || !AXValueGetValue((__bridge AXValueRef)p,kAXValueTypeCGPoint,&at) ||
            !AXValueGetValue((__bridge AXValueRef)s,kAXValueTypeCGSize,&size)) return -1;
        const CGFloat strip = 12, dock = 20, top = NSMaxY(NSScreen.screens.firstObject.frame);
        for (NSScreen *screen in NSScreen.screens) {
            NSRect all = screen.frame, free = screen.visibleFrame;
            if (!NSPointInRect(NSMakePoint(at.x+size.width/2, top-at.y-size.height/2), all)) continue;
            CGPoint to = at;
            if (NSMinY(free)-NSMinY(all) > dock) to.y = MAX(at.y, top-NSMinY(free)+strip-size.height);
            else if (NSMinX(free)-NSMinX(all) > dock) to.x = MIN(at.x, NSMinX(free)-strip);
            else if (NSMaxX(all)-NSMaxX(free) > dock) to.x = MAX(at.x, NSMaxX(free)+strip-size.width);
            else return 0;
            if (CGPointEqualToPoint(to, at)) return 1;
            AXValueRef value = AXValueCreate(kAXValueTypeCGPoint, &to);
            AXError error = AXUIElementSetAttributeValue(e, kAXPositionAttribute, value);
            CFRelease(value);
            return error == kAXErrorSuccess ? 1 : -1;
        }
        return 0;
    }
}
static void zoop_texts(AXUIElementRef e, NSString *words, int depth, int *left, NSMutableArray *found) {
    if (depth > 60 || --*left < 0 || found.count > 1) return;
    if ([zoop_attr(e,kAXRoleAttribute) isEqual:(__bridge id)kAXStaticTextRole]) {
        NSString *own = zoop_words(e,kAXValueAttribute);
        if (!own.length) own = zoop_words(e,kAXTitleAttribute);
        if (!own.length) own = zoop_words(e,kAXDescriptionAttribute);
        if ([own isEqual:words]) [found addObject:(__bridge id)e];
        return;
    }
    for (id kid in zoop_children(e)) zoop_texts((__bridge AXUIElementRef)kid,words,depth+1,left,found);
}
// Scrolls a window to the one text in it with these words. 1 asked for, 0 no such text or two.
int zoop_bring_text(unsigned int pid, unsigned int wid, const char *words) {
    @autoreleasepool {
        NSString *text = words ? [NSString stringWithUTF8String:words] : nil;
        if (!AXIsProcessTrusted() || !text.length) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        int left = 40000;
        NSMutableArray *found = [NSMutableArray array];
        if (w) zoop_texts((__bridge AXUIElementRef)w,text,0,&left,found);
        if (found.count != 1) return 0;
        return AXUIElementPerformAction((__bridge AXUIElementRef)found[0],CFSTR("AXScrollToVisible")) == kAXErrorSuccess;
    }
}
// What is written at a point of the screen, when it is a part of this program.
int zoop_text_at(unsigned int pid, double x, double y, char *buffer, size_t capacity) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef all = AXUIElementCreateSystemWide(), hit = NULL;
        AXUIElementSetMessagingTimeout(all, 1);
        AXError error = AXUIElementCopyElementAtPosition(all, (float)x, (float)y, &hit);
        CFRelease(all);
        if (error != kAXErrorSuccess || !hit) return 0;
        pid_t owner = 0;
        NSString *text = @"";
        if (AXUIElementGetPid(hit, &owner) == kAXErrorSuccess && owner == (pid_t)pid) {
            text = zoop_words(hit, kAXValueAttribute);
            if (!text.length) text = zoop_words(hit, kAXTitleAttribute);
            if (!text.length) text = zoop_words(hit, kAXDescriptionAttribute);
        }
        CFRelease(hit);
        return text.length && [text getCString:buffer maxLength:capacity encoding:NSUTF8StringEncoding];
    }
}
// The address of the page shown in a browser window. 1 loaded, 2 still loading, 0 no page.
int zoop_page(unsigned int pid, unsigned int wid, char *buffer, size_t capacity) {
    @autoreleasepool {
        buffer[0] = 0;
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        int left = 1500;
        id page = w ? zoop_web_area((__bridge AXUIElementRef)w,0,&left) : nil;
        if (!page) return 0;
        id at = zoop_attr((__bridge AXUIElementRef)page,kAXURLAttribute);
        if ([at isKindOfClass:NSURL.class]) at = [at absoluteString];
        if ([at isKindOfClass:NSString.class]) snprintf(buffer, capacity, "%s", [at UTF8String] ?: "");
        id done = zoop_attr((__bridge AXUIElementRef)page,CFSTR("AXLoaded"));
        return [done isKindOfClass:NSNumber.class] && ![done boolValue] ? 2 : 1;
    }
}
// The question that holds this whole app now, in a window of its own. 0: there is none.
unsigned int zoop_question(unsigned int pid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id all = zoop_attr(app,kAXWindowsAttribute);
        CFRelease(app);
        if ([all isKindOfClass:NSArray.class])
            for (id w in all) {
                CGWindowID wid = 0;
                if ([zoop_attr((__bridge AXUIElementRef)w,kAXModalAttribute) isEqual:@YES]
                    && _AXUIElementGetWindow((__bridge AXUIElementRef)w,&wid)==kAXErrorSuccess) return wid;
            }
        return 0;
    }
}
// Finder tells a file by its number on the disk. An app that saves puts a new file in its place, and
// Finder goes on telling the old number, which has no path any more. Then `name` is the name of it.
static NSURL *zoop_file_of(AXUIElementRef e, int depth, int *left, NSString **name) {
    if (depth > 5 || --*left < 0) return nil;
    id at = zoop_attr(e,kAXURLAttribute);
    if ([at isKindOfClass:NSString.class]) at = [NSURL URLWithString:at];
    if ([at isKindOfClass:NSURL.class] && [at isFileURL]) {
        if (![at path]) *name = zoop_words(e,kAXFilenameAttribute);
        return at;
    }
    for (id kid in zoop_children(e)) {
        NSURL *found = zoop_file_of((__bridge AXUIElementRef)kid,depth+1,left,name);
        if (found) return found;
    }
    return nil;
}
// The lists of files in a window, without the one at its side. Columns are several.
static void zoop_lists_in(AXUIElementRef e, int depth, int *left, NSMutableArray *found) {
    if (depth > 9 || --*left < 0) return;
    NSString *role = zoop_words(e,kAXRoleAttribute);
    if ([zoop_words(e,kAXDescriptionAttribute) isEqual:@"sidebar"]) return;
    if ([@[@"AXOutline",@"AXTable",@"AXList"] containsObject:role ?: @""]) {
        [found addObject:(__bridge id)e];
        return;
    }
    for (id kid in zoop_children(e)) zoop_lists_in((__bridge AXUIElementRef)kid,depth+1,left,found);
}
static NSArray *zoop_rows_of(AXUIElementRef list, BOOL selected) {
    BOOL rows = ![zoop_words(list,kAXRoleAttribute) isEqual:@"AXList"];
    id all = zoop_attr(list, selected ? (rows ? kAXSelectedRowsAttribute : kAXSelectedChildrenAttribute)
        : (rows ? kAXRowsAttribute : kAXChildrenAttribute));
    return [all isKindOfClass:NSArray.class] ? all : @[];
}
// The first file of a list with a path. A folder in it can be open, and is before what is in it.
static NSURL *zoop_first_file(AXUIElementRef list) {
    for (id one in zoop_rows_of(list,NO)) {
        int some = 60;
        NSString *name = nil;
        NSURL *at = zoop_file_of((__bridge AXUIElementRef)one,0,&some,&name);
        if (at.path) return at;
    }
    return nil;
}
// The folder that a row is in: one that is open in the list, or that of the list itself, `place`. The
// rows can also stand below a heading, which is no folder. Nil when it does not tell.
static NSString *zoop_folder_of(AXUIElementRef row, NSString *place) {
    id level = zoop_attr(row,kAXDisclosureLevelAttribute), by = zoop_attr(row,kAXDisclosedByRowAttribute);
    if (![level isKindOfClass:NSNumber.class]) return nil;
    if (!by) return [level intValue] ? nil : place;
    int some = 60;
    NSString *name = nil;
    NSURL *at = zoop_file_of((__bridge AXUIElementRef)by,0,&some,&name);
    if (at) return at.path;
    return [zoop_attr((__bridge AXUIElementRef)by,kAXDisclosureLevelAttribute) isEqual:@0] ? place : nil;
}
// All that is selected in a list, one line each, whatever it is: the next key goes to all of it. Its
// path, or its folder, "//" and its name when Finder has no path for it. "?" when nothing tells.
static NSArray<NSString *> *zoop_selected(AXUIElementRef list, NSString *place, BOOL *folder) {
    BOOL rows = ![zoop_words(list,kAXRoleAttribute) isEqual:@"AXList"];
    NSMutableArray *found = [NSMutableArray array];
    for (id one in zoop_rows_of(list,YES)) {
        int some = 60;
        NSString *name = nil, *line = @"?";
        NSURL *at = zoop_file_of((__bridge AXUIElementRef)one,0,&some,&name);
        if (at.path) line = at.path;
        else if (place && name.length && ![name containsString:@"/"]) {
            NSString *in = rows ? zoop_folder_of((__bridge AXUIElementRef)one,place) : place;
            if (in) line = [NSString stringWithFormat:@"%@//%@",in,name];
        }
        [found addObject:line];
        if (found.count == 1) *folder = at.path && at.hasDirectoryPath;
        if (found.count >= 200) break;
    }
    return found;
}
// The folder that a window of Finder shows, and in the lines after it all that is selected there, as
// Finder itself tells it (see zoop_selected). Nothing is read from the disk. The first line is empty
// when nothing in the folder tells where it is.
int zoop_picked(unsigned int pid, unsigned int wid, char *buffer, size_t capacity) {
    @autoreleasepool {
        buffer[0] = 0;
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        int left = 400;
        NSMutableArray *lists = [NSMutableArray array];
        if (!w) return 0;
        zoop_lists_in((__bridge AXUIElementRef)w,0,&left,lists);
        NSArray<NSString *> *on = @[];
        BOOL folder = NO;
        id last = lists.lastObject;
        NSString *place = last ? zoop_first_file((__bridge AXUIElementRef)last).path.stringByDeletingLastPathComponent : nil;
        for (id list in lists.reverseObjectEnumerator) {
            on = zoop_selected((__bridge AXUIElementRef)list,list==last ? place ?: @"" : nil,&folder);
            if (on.count) break;
        }
        // In columns an empty folder is the one that is selected before it.
        if (!place && lists.count > 1 && on.count == 1 && ![on[0] isEqual:@"?"] && ![on[0] containsString:@"//"])
            place = folder ? on[0] : on[0].stringByDeletingLastPathComponent;
        NSArray *lines = [@[place ?: @""] arrayByAddingObjectsFromArray:on];
        return [[lines componentsJoinedByString:@"\n"] getCString:buffer maxLength:capacity encoding:NSUTF8StringEncoding];
    }
}
// Goes up each time somebody copies something. What that is, is not read.
long zoop_copies(void) {
    @autoreleasepool { return (long)NSPasteboard.generalPasteboard.changeCount; }
}
// The window of an app that is in front already, over those of other apps.
int zoop_raise(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        CFRelease(app);
        return w && AXUIElementPerformAction((__bridge AXUIElementRef)w,kAXRaiseAction)==kAXErrorSuccess;
    }
}
// Some apps put themselves in front when something is opened in them, whatever the person is doing.
// Whether `app` is in front now instead of the app `to`.
// This app is ready: a window that it makes by itself is there, or is about to come.
int zoop_started(const char *path) {
    @autoreleasepool {
        NSString *at = [[NSString stringWithUTF8String:path ?: ""] stringByResolvingSymlinksInPath];
        for (NSRunningApplication *r in NSWorkspace.sharedWorkspace.runningApplications)
            if (r.finishedLaunching && [r.bundleURL.path.stringByResolvingSymlinksInPath isEqual:at]) return 1;
        return 0;
    }
}
int zoop_took_front(const char *app, unsigned int to) {
    @autoreleasepool {
        static OSStatus (*front)(ProcessSerialNumber *); static dispatch_once_t once;
        dispatch_once(&once, ^{ front = (OSStatus (*)(ProcessSerialNumber *))dlsym(RTLD_DEFAULT,"_SLPSGetFrontProcess"); });
        ProcessSerialNumber s = {0};
        pid_t pid = 0;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        if (front && front(&s)==noErr) GetProcessPID(&s,&pid);
#pragma clang diagnostic pop
        if (!pid || pid==(pid_t)to) return 0;
        NSString *name = [NSString stringWithUTF8String:app ?: ""];
        NSRunningApplication *r = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        return r && ([r.bundleURL.lastPathComponent.stringByDeletingPathExtension isEqual:name] || [r.localizedName isEqual:name]);
    }
}
// The window that lies over all others, with its app and the name of that. 0: none.
unsigned int zoop_top(unsigned int *pid, char *name, size_t capacity) {
    @autoreleasepool {
        NSArray *rows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly|kCGWindowListExcludeDesktopElements,kCGNullWindowID));
        for (NSDictionary *item in rows) {
            CGRect at = CGRectZero;
            CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)item[(id)kCGWindowBounds],&at);
            if ([item[(id)kCGWindowLayer] intValue]!=0 || at.size.height <= 100) continue;
            *pid = [item[(id)kCGWindowOwnerPID] unsignedIntValue];
            snprintf(name, capacity, "%s", [item[(id)kCGWindowOwnerName] UTF8String] ?: "");
            return [item[(id)kCGWindowNumber] unsignedIntValue];
        }
        return 0;
    }
}
// A question of macOS itself is on the screen, like the monthly one about recording it. As long as it
// is, no app can come to the front.
int zoop_system_asks(void) {
    @autoreleasepool {
        NSArray *rows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly|kCGWindowListExcludeDesktopElements,kCGNullWindowID));
        for (NSDictionary *item in rows) if ([item[(id)kCGWindowOwnerName] isEqual:@"UserNotificationCenter"]) return 1;
        return 0;
    }
}
// Tells an app what macOS tells it when it comes to the front or leaves it, and nobody else.
static BOOL zoop_tell(unsigned int pid, unsigned int wid, uint8_t kind, uint8_t what) {
    static OSStatus (*post)(ProcessSerialNumber *, uint8_t *);
    static dispatch_once_t once;
    dispatch_once(&once, ^{ post = (OSStatus (*)(ProcessSerialNumber *, uint8_t *))dlsym(RTLD_DEFAULT,"SLPSPostEventRecordTo"); });
    ProcessSerialNumber s = {0};
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    if (!post || GetProcessForPID((pid_t)pid,&s)!=noErr) return NO;
#pragma clang diagnostic pop
    uint8_t event[0xf8] = {0};
    event[4] = 0xf8; event[8] = kind;
    memcpy(event+0x3c,&wid,sizeof wid);
    if (kind==0x0d) event[0x8a] = what;
    else { event[0x3a] = 0x10; memset(event+0x20,0xff,0x10); }
    return post(&s,event)==noErr;
}
// The app takes itself for the one in front again no more.
void zoop_rest(unsigned int pid, unsigned int wid) { if (!zoop_front(pid)) zoop_tell(pid,wid,0x0d,2); }
// Chrome, and what is made from it, does nothing with a key while its window is on another Space.
static BOOL zoop_chromium(pid_t pid) {
    NSURL *in = [NSRunningApplication runningApplicationWithProcessIdentifier:pid].bundleURL;
    for (NSString *name in [NSFileManager.defaultManager contentsOfDirectoryAtPath:[in.path stringByAppendingPathComponent:@"Contents/Frameworks"] error:nil])
        if ([name hasSuffix:@" Framework.framework"]) return YES;
    return NO;
}
// This window takes keys as if it were in front, and the person's stays there. As focus without raise
// in yabai and in cua. 0 when it does not, or when keys sent to the app would not reach what is open
// in it: a panel or a menu.
int zoop_wake(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !pid || !wid || zoop_front(pid)) return 0;
        BOOL shown = NO;
        for (NSDictionary *item in (NSArray *)CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly|kCGWindowListExcludeDesktopElements,kCGNullWindowID)))
            shown |= [item[(id)kCGWindowNumber] unsignedIntValue]==wid;
        if ((!shown && zoop_chromium((pid_t)pid)) || zoop_menu_open(pid)) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 0.4);
        BOOL (^there)(void) = ^{
            id w = zoop_attr(app,kAXFocusedWindowAttribute);
            CGWindowID own = 0;
            return (BOOL)([zoop_attr(app,kAXFrontmostAttribute) boolValue] && w && CFGetTypeID((__bridge CFTypeRef)w)==AXUIElementGetTypeID() &&
                _AXUIElementGetWindow((__bridge AXUIElementRef)w,&own)==kAXErrorSuccess && own==wid);
        };
        BOOL on = there();
        if (!on && zoop_tell(pid,wid,0x0d,1) && zoop_tell(pid,wid,1,0) && zoop_tell(pid,wid,2,0))
            for (int i = 0; i < 100 && !on; i++) { usleep(8000); on = there(); }
        CFRelease(app);
        zoop_behind = (pid_t)pid;
        if (on && zoop_in_panel()) on = NO;
        zoop_behind = 0;
        if (!on) zoop_rest(pid,wid);
        return on;
    }
}
// This window has the front and the keyboard again, at once.
int zoop_give_front(unsigned int pid, unsigned int wid) {
    static OSStatus (*set)(ProcessSerialNumber *, uint32_t, uint32_t);
    static dispatch_once_t once;
    dispatch_once(&once, ^{ set = (OSStatus (*)(ProcessSerialNumber *, uint32_t, uint32_t))dlsym(RTLD_DEFAULT,"_SLPSSetFrontProcessWithOptions"); });
    ProcessSerialNumber s = {0};
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    if (!set || GetProcessForPID((pid_t)pid,&s)!=noErr) return 0;
#pragma clang diagnostic pop
    return set(&s,wid,0x200)==noErr && zoop_tell(pid,wid,1,0) && zoop_tell(pid,wid,2,0);
}
// Did the person go somewhere else themselves in the last seconds: a click, or cmd+tab?
int zoop_went(double seconds) {
    return CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState,kCGEventLeftMouseDown) < seconds
        || (CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState) & kCGEventFlagMaskCommand);
}
// Of all files that are chosen in this window, only the one at this place stays chosen. Finder does
// nothing at a click on one of them. 1: it is the only one now.
int zoop_only(unsigned int pid, unsigned int wid, double x, double y) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 1);
        id w = zoop_window(app, wid);
        AXUIElementRef at = NULL;
        AXError found = AXUIElementCopyElementAtPosition(app,(float)x,(float)y,&at);
        CFRelease(app);
        id e = found==kAXErrorSuccess ? CFBridgingRelease(at) : nil, one = nil, list = nil;
        CFStringRef what = kAXSelectedChildrenAttribute;
        // From the picture or the name up to the file in its list, and to the window.
        BOOL own = NO;
        for (int i = 0; i < 14 && w && e && CFGetTypeID((__bridge CFTypeRef)e)==AXUIElementGetTypeID(); i++) {
            if (CFEqual((__bridge CFTypeRef)e,(__bridge CFTypeRef)w)) { own = YES; break; }
            id up = zoop_attr((__bridge AXUIElementRef)e,kAXParentAttribute);
            NSString *role = zoop_words((__bridge AXUIElementRef)e,kAXRoleAttribute);
            NSString *of = up ? zoop_words((__bridge AXUIElementRef)up,kAXRoleAttribute) : nil;
            if (!one && ([role isEqual:@"AXRow"] || [of isEqual:@"AXList"])) {
                one = e;
                if ([role isEqual:@"AXRow"]) what = kAXSelectedRowsAttribute;
            }
            // The list in a list is only a group of its icons.
            if (one && [@[@"AXList",@"AXOutline",@"AXTable"] containsObject:of ?: @""]) list = up;
            e = up;
        }
        if (!own || !one || !list) return 0;
        AXUIElementRef all = (__bridge AXUIElementRef)list;
        if (AXUIElementSetAttributeValue(all,what,(__bridge CFArrayRef)@[one])!=kAXErrorSuccess) return 0;
        for (int i = 0; i < 10; i++) {
            usleep(60000);
            NSArray *now = zoop_attr(all,what);
            if ([now isKindOfClass:NSArray.class] && now.count==1 && CFEqual((__bridge CFTypeRef)now[0],(__bridge CFTypeRef)one)) return 1;
        }
        return 0;
    }
}
// Main-thread only. No WebView, input handling or activation.
void zoop_overlay(int active, int refresh) {
    static NSMutableArray<NSPanel *> *panels;
    if (active && !refresh && panels.count) return;
    for (NSPanel *p in panels) [p orderOut:nil];
    panels = nil;
    if (!active) return;
    panels = [NSMutableArray new];
    for (NSScreen *screen in NSScreen.screens) {
        NSPanel *p = [[NSPanel alloc] initWithContentRect:screen.frame
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        p.opaque = NO;
        p.backgroundColor = [NSColor colorWithRed:0.09 green:0.13 blue:0.16 alpha:0.065];
        p.ignoresMouseEvents = YES;
        p.hasShadow = NO;
        p.hidesOnDeactivate = NO;
        p.level = NSFloatingWindowLevel-1;
        p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces|NSWindowCollectionBehaviorFullScreenAuxiliary|NSWindowCollectionBehaviorIgnoresCycle;
        p.contentView.wantsLayer = YES;
        p.contentView.layer.borderWidth = 3;
        p.contentView.layer.borderColor = NSColor.systemRedColor.CGColor;
        [p orderFrontRegardless];
        [panels addObject:p];
    }
}

int zoop_project(char *buffer, size_t capacity) {
    if (![NSThread isMainThread]) return -1;
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.canChooseDirectories = YES;
    panel.canChooseFiles = NO;
    panel.allowsMultipleSelection = NO;
    panel.canCreateDirectories = NO;
    panel.prompt = @"Use folder";
    panel.message = @"New commands and shells will receive this path as ZOOP_PROJECT for this session. This does not restrict access to this folder.";
    if ([panel runModal] != NSModalResponseOK) return 0;
    return [panel.URL getFileSystemRepresentation:buffer maxLength:capacity] ? 1 : -1;
}

#import <AVFoundation/AVFoundation.h>
// Called from a worker, never with the session lock held.
// 0 not asked, 1 restricted, 2 denied, 3 allowed. Never prompts.
int zoop_mic_status(void) {
    return (int)[AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
}
int zoop_request_microphone(void) {
    AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
    if (status != AVAuthorizationStatusNotDetermined) return status == AVAuthorizationStatusAuthorized;
    dispatch_semaphore_t reply = dispatch_semaphore_create(0);
    __block BOOL approved = NO;
    [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted){
        approved = granted;
        dispatch_semaphore_signal(reply);
    }];
    return dispatch_semaphore_wait(reply, dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC)) == 0 && approved;
}
