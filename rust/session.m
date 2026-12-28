#import <Cocoa/Cocoa.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>

// Notify Rust synchronously on lock, fast user switch, sleep or display changes.
// Only report the kind of physical event. Never collect keystrokes.
void zoop_observe(void (*event)(int)) {
    void (^stop)(NSNotification *) = ^(NSNotification *note) { (void)note; event(0); };
    [NSDistributedNotificationCenter.defaultCenter addObserverForName:@"com.apple.screenIsLocked" object:nil queue:nil usingBlock:stop];
    for (NSString *name in @[NSWorkspaceWillSleepNotification,NSWorkspaceSessionDidResignActiveNotification,NSWorkspaceScreensDidSleepNotification]) {
        [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:name object:nil queue:nil usingBlock:stop];
    }
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidChangeScreenParametersNotification object:nil queue:nil usingBlock:^(NSNotification *n) {(void)n;event(2);}];
}
void zoop_request_access(void) {
    static dispatch_once_t prompt;
    dispatch_once(&prompt, ^{
        if (!AXIsProcessTrusted()) {
            NSDictionary *options = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES};
            AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
        }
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
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(sys, 0.4);
        id focused = zoop_attr(sys,kAXFocusedUIElementAttribute);
        CFRelease(sys);
        if (!focused || CFGetTypeID((__bridge CFTypeRef)focused)!=AXUIElementGetTypeID()) REFUSE("no focused element");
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

// Chromium stops updating the accessibility tree of a covered or background
// window, so a read after an action can show the page from before it. One
// hit-test in the middle of the window (read-only) brings the tree up to date.
void zoop_ax_wake(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !pid || !wid) return;
        AXUIElementRef app = AXUIElementCreateApplication((pid_t)pid);
        AXUIElementSetMessagingTimeout(app, 0.3);
        id w = zoop_window(app, wid);
        CGPoint at; CGSize size;
        id p = w ? zoop_attr((__bridge AXUIElementRef)w,kAXPositionAttribute) : nil;
        id z = w ? zoop_attr((__bridge AXUIElementRef)w,kAXSizeAttribute) : nil;
        if (p && z && CFGetTypeID((__bridge CFTypeRef)p)==AXValueGetTypeID() && CFGetTypeID((__bridge CFTypeRef)z)==AXValueGetTypeID() &&
            AXValueGetValue((__bridge AXValueRef)p,kAXValueCGPointType,&at) && AXValueGetValue((__bridge AXValueRef)z,kAXValueCGSizeType,&size) &&
            size.width > 0 && size.height > 0) {
            AXUIElementRef hit = NULL;
            if (AXUIElementCopyElementAtPosition(app, at.x + size.width/2, at.y + size.height/2, &hit)==kAXErrorSuccess && hit) CFRelease(hit);
        }
        CFRelease(app);
    }
}

// Save and Open panels, and the box for the path of a folder, are drawn by a process
// of their own, and keys posted to the app itself never reach them. Whether the keyboard focus is in one.
static BOOL zoop_in_panel(void) {
    AXUIElementRef sys = AXUIElementCreateSystemWide();
    AXUIElementSetMessagingTimeout(sys, 0.4);
    id at = zoop_attr(sys,kAXFocusedUIElementAttribute);
    CFRelease(sys);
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
// A dropdown that also takes text shows a value written to it, and its app takes it only once
// it is confirmed, as with return in the box. That one can be in the window itself.
// 1 done, 2 chosen but not seen, 0 no such control, -1 no such option (they are in the buffer).
int zoop_in_sheet(unsigned int pid, unsigned int wid, const char *role, const char *ident, const char *name, const char *option, char *buffer, size_t capacity) {
    @autoreleasepool {
        buffer[0] = 0;
        NSDictionary *kinds = @{@"button":@[@"AXButton"],@"menubutton":@[@"AXMenuButton"],@"combobox":@[@"AXPopUpButton",@"AXComboBox"],@"checkbox":@[@"AXCheckBox"],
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
        BOOL inWindow = !sheet;
        if (inWindow) sheet = root;
        if (!sheet) return 0;
        int left = 4000;
        NSMutableArray *found = [NSMutableArray array];
        zoop_controls((__bridge AXUIElementRef)sheet,roles,@(ident),@(name),0,&left,found);
        if (found.count!=1 || left<0) return 0;
        AXUIElementRef e = (__bridge AXUIElementRef)found[0];
        id enabled = zoop_attr(e,kAXEnabledAttribute);
        if (enabled && ![enabled boolValue]) return 0;
        BOOL box = [zoop_words(e,kAXRoleAttribute) isEqual:@"AXComboBox"];
        if (inWindow && !box) return 0;
        if (box && option) {
            AXUIElementSetMessagingTimeout(e, 1);
            NSString *text = @(option);
            if (AXUIElementSetAttributeValue(e,kAXValueAttribute,(__bridge CFTypeRef)text)!=kAXErrorSuccess ||
                AXUIElementPerformAction(e,kAXConfirmAction)!=kAXErrorSuccess) return 0;
            usleep(150000);
            return [zoop_words(e,kAXValueAttribute) isEqual:text] ? 1 : 2;
        }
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
// Send one shortcut ("cmd+shift+g", "return") as the keyboard would, to the Save
// or Open panel or the open menu of the app in front. 0: neither, 1: sent, -1: failed.
int zoop_real_key(unsigned int pid, const char *combo) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !(zoop_in_panel() || zoop_menu_open(pid))) return 0;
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
        __block CGEventFlags flags = 0;
        void (^send)(CGKeyCode, BOOL, CGEventFlags) = ^(CGKeyCode k, BOOL down, CGEventFlags extra) {
            CGEventRef e = CGEventCreateKeyboardEvent(own, k, down);
            if (!e) return;
            CGEventSetFlags(e, flags | extra);
            CGEventPost(kCGSessionEventTap, e);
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

// The focused element, retained (NULL if none), so typing can stop the moment
// focus moves elsewhere. Release with zoop_focus_release.
const void *zoop_focus_mark(void) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return NULL;
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(sys, 0.4);
        id focused = zoop_attr(sys,kAXFocusedUIElementAttribute);
        CFRelease(sys);
        if (!focused || CFGetTypeID((__bridge CFTypeRef)focused)!=AXUIElementGetTypeID()) return NULL;
        return CFBridgingRetain(focused);
    }
}
int zoop_focus_same(const void *mark) {
    @autoreleasepool {
        if (!mark) return 0;
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(sys, 0.4);
        id focused = zoop_attr(sys,kAXFocusedUIElementAttribute);
        CFRelease(sys);
        return focused && CFEqual((__bridge CFTypeRef)focused, (CFTypeRef)mark);
    }
}
void zoop_focus_release(const void *mark) { if (mark) CFRelease((CFTypeRef)mark); }

// A box for the name of a file opens with the name selected and its ending (".txt") not. What is
// typed goes before that ending. 1 when it is like that now, with the ending in the buffer.
int zoop_kept_ending(char *buffer, size_t capacity) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(sys, 0.4);
        id focused = zoop_attr(sys,kAXFocusedUIElementAttribute);
        CFRelease(sys);
        if (!focused || CFGetTypeID((__bridge CFTypeRef)focused)!=AXUIElementGetTypeID()) return 0;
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

// The text selected in the box with the cursor, so that whoever selected it by keys can check.
int zoop_selection(char *buffer, size_t capacity) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(sys, 0.4);
        id focused = zoop_attr(sys,kAXFocusedUIElementAttribute);
        CFRelease(sys);
        if (!focused || CFGetTypeID((__bridge CFTypeRef)focused)!=AXUIElementGetTypeID()) return 0;
        AXUIElementRef e = (__bridge AXUIElementRef)focused;
        if ([zoop_attr(e,kAXSubroleAttribute) isEqual:(__bridge id)kAXSecureTextFieldSubrole]) return 0;
        NSString *text = zoop_attr(e,kAXSelectedTextAttribute);
        if (![text isKindOfClass:NSString.class]) return 0;
        if (text.length > 200) text = [[text substringToIndex:200] stringByAppendingString:@"…"];
        snprintf(buffer, capacity, "%s", text.UTF8String ?: "");
        return 1;
    }
}

// The labels of the focused text input, never its value (possibly empty); NULL
// when focus is not in a text input. A password field reports "password".
static char zoop_labels[4096];
const char *zoop_focused_input(void) {
    @autoreleasepool {
        zoop_labels[0] = 0;
        if (!AXIsProcessTrusted()) return NULL;
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(sys, 0.4);
        id focused = zoop_attr(sys,kAXFocusedUIElementAttribute);
        CFRelease(sys);
        if (!focused || CFGetTypeID((__bridge CFTypeRef)focused)!=AXUIElementGetTypeID()) return NULL;
        AXUIElementRef elem = (__bridge AXUIElementRef)focused;
        NSString *role = zoop_attr(elem,kAXRoleAttribute);
        NSString *sub = zoop_attr(elem,kAXSubroleAttribute);
        if ([sub isEqual:@"AXSecureTextField"] || [role isEqual:@"AXSecureTextField"]) {
            snprintf(zoop_labels, sizeof zoop_labels, "password");
            return zoop_labels;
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
