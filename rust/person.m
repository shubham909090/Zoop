// What the person at this computer does, for an agent that follows them or a rule of theirs, and
// the mouse of a person who uses this computer from another one.
// A key that writes something is told as "a key", never which one. What was written is read from the
// box afterwards, and never from a private one.
#import <Cocoa/Cocoa.h>
#import <ApplicationServices/ApplicationServices.h>

// Marks what a person does here from another computer. An agent's own steps have no mark, and no
// hardware behind them, so nobody takes them for the person's.
#define ZOOP_HAND 0x5A4F4F50

static id person_attr(AXUIElementRef e, CFStringRef name) {
    CFTypeRef result = NULL;
    return AXUIElementCopyAttributeValue(e, name, &result) == kAXErrorSuccess ? CFBridgingRelease(result) : nil;
}
static BOOL person_is(id v) { return v && CFGetTypeID((__bridge CFTypeRef)v) == AXUIElementGetTypeID(); }
static NSString *person_tidy(id v, NSUInteger most) {
    if (![v isKindOfClass:NSString.class]) return @"";
    NSArray *parts = [v componentsSeparatedByCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    NSString *s = [[parts filteredArrayUsingPredicate:[NSPredicate predicateWithFormat:@"length > 0"]] componentsJoinedByString:@" "];
    return s.length > most ? [s substringToIndex:[s rangeOfComposedCharacterSequenceAtIndex:most].location] : s;
}
static NSString *person_words(AXUIElementRef e, CFStringRef name) { return person_tidy(person_attr(e, name), 200); }
static NSArray *person_kids(AXUIElementRef e) {
    id kids = person_attr(e, kAXChildrenAttribute);
    return [kids isKindOfClass:NSArray.class] ? kids : @[];
}
static BOOL person_own_name(AXUIElementRef e) {
    for (NSString *name in @[(id)kAXTitleAttribute, (id)kAXDescriptionAttribute, (id)kAXPlaceholderValueAttribute, @"AXDOMIdentifier"])
        if (person_words(e, (__bridge CFStringRef)name).length) return YES;
    NSString *made = person_words(e, kAXIdentifierAttribute).lowercaseString;
    for (NSString *word in @[@"otp", @"pass", @"pin", @"code", @"secret", @"token", @"cvv", @"cvc", @"card"]) if ([made containsString:word]) return YES;
    return person_is(person_attr(e, kAXTitleUIElementAttribute)) || [person_words(e, kAXSubroleAttribute) isEqual:@"AXSecureTextField"];
}
static void person_inside(AXUIElementRef e, int depth, int *left, NSMutableArray *found) {
    if (depth > 5 || found.count >= 8 || --*left < 0) return;
    for (id kid in person_kids(e)) {
        if (!person_is(kid)) continue;
        AXUIElementRef k = (__bridge AXUIElementRef)kid;
        NSString *role = person_words(k, kAXRoleAttribute), *text = @"";
        if ([role isEqual:@"AXStaticText"]) text = person_words(k, kAXValueAttribute);
        else if ([role isEqual:@"AXTextField"]) {
            // The name of a file in a list. A box with a name of its own is one to write in, and what is in it is nobody's business.
            if (!person_own_name(k)) text = person_words(k, kAXValueAttribute);
        }
        else if ([role isEqual:@"AXImage"]) text = person_words(k, kAXDescriptionAttribute);
        if (text.length && ![found containsObject:text]) [found addObject:text];
        else person_inside(k, depth + 1, left, found);
    }
}
static NSString *person_text(AXUIElementRef e) {
    int left = 60;
    NSMutableArray *found = [NSMutableArray array];
    person_inside(e, 0, &left, found);
    return person_tidy([found componentsJoinedByString:@" "], 120);
}
// The name on it, as the list of a window has it.
static NSString *person_name(AXUIElementRef e, NSString *role) {
    NSString *s = person_words(e, kAXTitleAttribute);
    if (!s.length) s = person_words(e, kAXDescriptionAttribute);
    if (s.length) return s;
    id label = person_attr(e, kAXTitleUIElementAttribute);
    if (person_is(label)) {
        s = person_words((__bridge AXUIElementRef)label, kAXValueAttribute);
        if (!s.length) s = person_words((__bridge AXUIElementRef)label, kAXTitleAttribute);
        if (s.length) return s;
    }
    if ([@[@"AXTextField", @"AXTextArea", @"AXComboBox"] containsObject:role])
        return person_words(e, kAXPlaceholderValueAttribute);
    if ([@[@"AXStaticText", @"AXHeading", @"AXPopUpButton"] containsObject:role]) s = person_words(e, kAXValueAttribute);
    if (!s.length) s = person_text(e);
    return s.length ? s : person_words(e, kAXHelpAttribute);
}
static char *person_json(NSDictionary *v) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:v options:0 error:nil];
    if (!data) return NULL;
    char *out = malloc(data.length + 1);
    if (!out) return NULL;
    memcpy(out, data.bytes, data.length);
    out[data.length] = 0;
    return out;
}
static NSString *person_app(pid_t pid) {
    return [NSRunningApplication runningApplicationWithProcessIdentifier:pid].localizedName ?: @"";
}
static BOOL person_secure(AXUIElementRef e) {
    return [person_words(e, kAXSubroleAttribute) isEqual:@"AXSecureTextField"] || [person_words(e, kAXRoleAttribute) isEqual:@"AXSecureTextField"];
}

// What is at this place of the screen, before the app does anything with the click. To be freed.
char *zoop_person_at(double x, double y) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return NULL;
        AXUIElementRef all = AXUIElementCreateSystemWide(), hit = NULL;
        AXUIElementSetMessagingTimeout(all, 0.5);
        AXError error = AXUIElementCopyElementAtPosition(all, (float)x, (float)y, &hit);
        CFRelease(all);
        id e = CFBridgingRelease(hit);
        if (error != kAXErrorSuccess || !e) return NULL;
        pid_t pid = 0;
        AXUIElementGetPid((__bridge AXUIElementRef)e, &pid);
        NSString *bundle = [NSRunningApplication runningApplicationWithProcessIdentifier:pid].bundleIdentifier ?: @"";
        BOOL finder = [bundle isEqual:@"com.apple.finder"];
        NSSet *acts = [NSSet setWithArray:@[@"AXButton", @"AXLink", @"AXCheckBox", @"AXRadioButton", @"AXPopUpButton", @"AXMenuButton", @"AXMenuItem",
            @"AXMenuBarItem", @"AXTextField", @"AXTextArea", @"AXComboBox", @"AXSlider", @"AXIncrementor", @"AXDisclosureTriangle", @"AXDockItem", @"AXTab", @"AXSwitch"]];
        NSSet *rows = [NSSet setWithArray:@[@"AXRow", @"AXCell", @"AXOutlineRow"]];
        NSSet *ends = [NSSet setWithArray:@[@"AXWindow", @"AXSheet", @"AXApplication", @"AXWebArea", @"AXSystemWide"]];
        id best = nil, row = nil, one = e;
        for (int i = 0; i < 14 && person_is(one); i++) {
            AXUIElementRef now = (__bridge AXUIElementRef)one;
            NSString *role = person_words(now, kAXRoleAttribute);
            if ([ends containsObject:role]) break;
            // The name of a file is a box to Finder, and a file to everybody else.
            BOOL file = finder && [@[@"AXTextField", @"AXImage", @"AXStaticText"] containsObject:role];
            if (!best && [acts containsObject:role] && !file) best = one;
            if (!row && [rows containsObject:role]) row = one;
            if (best && row) break;
            one = person_attr(now, kAXParentAttribute);
        }
        NSString *kind = nil, *name = @"", *beside = @"";
        if (!best && row) best = row;
        if (!best) best = e;
        AXUIElementRef b = (__bridge AXUIElementRef)best;
        kind = person_words(b, kAXRoleAttribute);
        BOOL secret = person_secure(b);
        if ([kind isEqual:@"AXMenuItem"]) {
            // File > Export > PDF. A menu of the right mouse button has no bar above it.
            NSMutableArray *path = [NSMutableArray array];
            BOOL bar = NO;
            id up = best;
            for (int i = 0; i < 12 && person_is(up) && !bar; i++) {
                AXUIElementRef u = (__bridge AXUIElementRef)up;
                NSString *role = person_words(u, kAXRoleAttribute);
                bar = [role isEqual:@"AXMenuBarItem"];
                if (bar || [role isEqual:@"AXMenuItem"]) [path insertObject:person_words(u, kAXTitleAttribute) atIndex:0];
                up = person_attr(u, kAXParentAttribute);
            }
            name = bar ? [path componentsJoinedByString:@" > "] : path.lastObject ?: @"";
        } else if (row && best == row) {
            name = person_text((__bridge AXUIElementRef)row);
            // In a list of several columns the first words are the name.
            if (finder) {
                int left = 60;
                NSMutableArray *found = [NSMutableArray array];
                person_inside((__bridge AXUIElementRef)row, 0, &left, found);
                name = found.firstObject ?: @"";
            }
        } else {
            name = person_name(b, kind);
            if (finder && !name.length) name = person_words(b, kAXValueAttribute);
            if (row) beside = person_text((__bridge AXUIElementRef)row);
        }
        id window = person_attr(b, kAXWindowAttribute);
        NSMutableDictionary *v = [@{@"pid": @(pid), @"app": person_app(pid), @"kind": kind, @"name": name, @"private": @(secret)} mutableCopy];
        if (beside.length && ![beside isEqual:name]) v[@"row"] = beside;
        if (person_is(window)) v[@"window"] = person_words((__bridge AXUIElementRef)window, kAXTitleAttribute);
        return person_json(v);
    }
}

// What a box holds. A long text is not read as a whole each time: only the line with the cursor.
static void person_value(AXUIElementRef e, NSMutableDictionary *v) {
    id many = person_attr(e, kAXNumberOfCharactersAttribute);
    if (![many isKindOfClass:NSNumber.class] || [many longValue] <= 20000) {
        id value = person_attr(e, kAXValueAttribute);
        if ([value isKindOfClass:NSString.class] && [value length] <= 20000) v[@"value"] = value;
        return;
    }
    id line = person_attr(e, kAXInsertionPointLineNumberAttribute);
    CFTypeRef range = NULL, text = NULL;
    if (line && AXUIElementCopyParameterizedAttributeValue(e, kAXRangeForLineParameterizedAttribute, (__bridge CFTypeRef)line, &range) == kAXErrorSuccess && range) {
        if (AXUIElementCopyParameterizedAttributeValue(e, kAXStringForRangeParameterizedAttribute, range, &text) == kAXErrorSuccess && text) {
            id words = CFBridgingRelease(text);
            if ([words isKindOfClass:NSString.class] && [words length] <= 4000) { v[@"value"] = words; v[@"line"] = line; }
        }
        CFRelease(range);
    }
}
// The box with the cursor, kept (NULL: there is none), and what it holds. A private one tells only
// that it is one. Both are to be given back: zoop_focus_release and free.
const void *zoop_person_box(char **json) {
    @autoreleasepool {
        *json = NULL;
        if (!AXIsProcessTrusted()) return NULL;
        AXUIElementRef all = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(all, 0.4);
        id at = person_attr(all, kAXFocusedUIElementAttribute);
        CFRelease(all);
        if (!person_is(at)) return NULL;
        AXUIElementRef e = (__bridge AXUIElementRef)at;
        pid_t pid = 0;
        AXUIElementGetPid(e, &pid);
        NSString *role = person_words(e, kAXRoleAttribute);
        BOOL secret = person_secure(e);
        NSMutableDictionary *v = [@{@"pid": @(pid), @"app": person_app(pid), @"kind": role, @"name": secret ? @"" : person_name(e, role), @"private": @(secret)} mutableCopy];
        // All it is called, to see from any of it that it is a private one.
        NSMutableArray *labels = [NSMutableArray array];
        for (NSString *name in @[(id)kAXTitleAttribute, (id)kAXPlaceholderValueAttribute, (id)kAXIdentifierAttribute, (id)kAXDescriptionAttribute, @"AXDOMIdentifier"]) {
            NSString *s = person_words(e, (__bridge CFStringRef)name);
            if (s.length) [labels addObject:s];
        }
        v[@"labels"] = labels;
        *json = person_json(v);
        return CFBridgingRetain(at);
    }
}
// The same one again: what it holds now. NULL when it is gone. Only for one that is not private.
char *zoop_person_value(const void *box) {
    @autoreleasepool {
        AXUIElementRef e = (AXUIElementRef)box;
        if (!e || person_secure(e) || !person_words(e, kAXRoleAttribute).length) return NULL;
        NSMutableDictionary *v = [NSMutableDictionary dictionary];
        person_value(e, v);
        return person_json(v);
    }
}
int zoop_person_same(const void *a, const void *b) { return a && b && CFEqual(a, b); }

extern AXError _AXUIElementGetWindow(AXUIElementRef, CGWindowID *);
// The app and the window that the person is in. To be freed.
char *zoop_person_place(void) {
    @autoreleasepool {
        NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
        if (!front || !AXIsProcessTrusted()) return NULL;
        AXUIElementRef app = AXUIElementCreateApplication(front.processIdentifier);
        AXUIElementSetMessagingTimeout(app, 0.4);
        id w = person_attr(app, kAXFocusedWindowAttribute) ?: person_attr(app, kAXMainWindowAttribute);
        CFRelease(app);
        CGWindowID wid = 0;
        NSMutableDictionary *v = [@{@"pid": @(front.processIdentifier), @"app": front.localizedName ?: @""} mutableCopy];
        if (person_is(w)) {
            AXUIElementRef e = (__bridge AXUIElementRef)w;
            _AXUIElementGetWindow(e, &wid);
            v[@"title"] = person_words(e, kAXTitleAttribute);
            id file = person_attr(e, kAXDocumentAttribute);
            NSURL *at = [file isKindOfClass:NSString.class] ? [NSURL URLWithString:file] : nil;
            if (at.isFileURL && at.path) v[@"file"] = at.path;
        }
        v[@"wid"] = @(wid);
        return person_json(v);
    }
}

// The name of a key that does something, with what is held. Empty for one that writes.
static NSString *person_key(NSEvent *e) {
    static NSDictionary *named; static dispatch_once_t once;
    dispatch_once(&once, ^{
        named = @{@36:@"return", @76:@"return", @48:@"tab", @53:@"escape", @51:@"backspace", @117:@"delete", @115:@"home", @119:@"end", @116:@"pageup",
            @121:@"pagedown", @123:@"left", @124:@"right", @125:@"down", @126:@"up", @49:@"space", @122:@"f1", @120:@"f2", @99:@"f3", @118:@"f4", @96:@"f5",
            @97:@"f6", @98:@"f7", @100:@"f8", @101:@"f9", @109:@"f10", @103:@"f11", @111:@"f12"};
    });
    NSEventModifierFlags f = e.modifierFlags;
    BOOL held = (f & (NSEventModifierFlagCommand | NSEventModifierFlagControl)) != 0;
    NSString *key = named[@(e.keyCode)];
    if (!held && (!key || [@[@"space", @"backspace", @"delete"] containsObject:key])) return @"";
    if (!key) {
        key = [e charactersByApplyingModifiers:0].lowercaseString ?: @"";
        if (key.length != 1 || [key characterAtIndex:0] <= 32) return @"";
    }
    NSMutableString *all = [NSMutableString string];
    if (f & NSEventModifierFlagCommand) [all appendString:@"cmd+"];
    if (f & NSEventModifierFlagControl) [all appendString:@"ctrl+"];
    if (f & NSEventModifierFlagOption) [all appendString:@"alt+"];
    if (f & NSEventModifierFlagShift) [all appendString:@"shift+"];
    [all appendString:key];
    return all;
}
// Tells of each click and key of the person from now on, or no more (NULL). It only listens: nothing
// waits for it. The Accessibility permission that Zoop has is enough for that.
// kind: 1 button down, 2 up, 3 right button, 4 a key.
int zoop_person_listen(void (*event)(int kind, double x, double y, int clicks, const char *key)) {
    static id monitor;
    __block int on = 1;
    dispatch_block_t change = ^{
        if (monitor) [NSEvent removeMonitor:monitor];
        monitor = nil;
        if (!event) return;
        if (!AXIsProcessTrusted()) { on = 0; return; }
        NSEventMask what = NSEventMaskLeftMouseDown | NSEventMaskLeftMouseUp | NSEventMaskRightMouseDown | NSEventMaskKeyDown;
        monitor = [NSEvent addGlobalMonitorForEventsMatchingMask:what handler:^(NSEvent *e) {
            CGEventRef c = e.CGEvent;
            if (!c || (CGEventGetIntegerValueField(c, kCGEventSourceUnixProcessID) != 0 &&
                       CGEventGetIntegerValueField(c, kCGEventSourceUserData) != ZOOP_HAND)) return;
            CGPoint at = CGEventGetLocation(c);
            if (e.type == NSEventTypeKeyDown) event(4, at.x, at.y, e.isARepeat, person_key(e).UTF8String);
            else event(e.type == NSEventTypeLeftMouseDown ? 1 : e.type == NSEventTypeLeftMouseUp ? 2 : 3, at.x, at.y, (int)e.clickCount, "");
        }];
        on = monitor != nil;
    };
    if (NSThread.isMainThread) change(); else dispatch_sync(dispatch_get_main_queue(), change);
    return on;
}

// ---- the hand of a person at another computer ----

static CGEventSourceRef person_hand(void) {
    static CGEventSourceRef source; static dispatch_once_t once;
    dispatch_once(&once, ^{
        source = CGEventSourceCreate(kCGEventSourceStateHIDSystemState);
        if (source) {
            CGEventSourceSetUserData(source, ZOOP_HAND);
            // Whoever sits at this computer can go on using it at the same moment.
            CGEventSourceSetLocalEventsSuppressionInterval(source, 0);
        }
    });
    return source;
}
// kind: 0 moves, 1 presses, 2 lets go. button: 0 left, 1 right, 2 middle. held: the button that is
// down while it moves, or -1. flags: 1 shift, 2 ctrl, 4 alt, 8 cmd.
static CGEventFlags person_flags(int flags) {
    return (flags & 1 ? kCGEventFlagMaskShift : 0) | (flags & 2 ? kCGEventFlagMaskControl : 0) |
        (flags & 4 ? kCGEventFlagMaskAlternate : 0) | (flags & 8 ? kCGEventFlagMaskCommand : 0);
}
int zoop_hand_mouse(int kind, double x, double y, int button, int held, int clicks, int flags) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return 0;
        static const CGEventType down[] = {kCGEventLeftMouseDown, kCGEventRightMouseDown, kCGEventOtherMouseDown};
        static const CGEventType up[] = {kCGEventLeftMouseUp, kCGEventRightMouseUp, kCGEventOtherMouseUp};
        static const CGEventType drag[] = {kCGEventLeftMouseDragged, kCGEventRightMouseDragged, kCGEventOtherMouseDragged};
        int b = kind ? button : held;
        if (b > 2 || b < (kind ? 0 : -1)) return 0;
        CGEventType type = kind == 1 ? down[b] : kind == 2 ? up[b] : b >= 0 ? drag[b] : kCGEventMouseMoved;
        CGEventRef e = CGEventCreateMouseEvent(person_hand(), type, CGPointMake(x, y), (CGMouseButton)(b < 0 ? 0 : b));
        if (!e) return 0;
        CGEventSetFlags(e, person_flags(flags));
        if (kind) CGEventSetIntegerValueField(e, kCGMouseEventClickState, clicks);
        CGEventPost(kCGHIDEventTap, e);
        CFRelease(e);
        return 1;
    }
}
int zoop_hand_wheel(int dx, int dy, int flags) {
    CGEventRef e = CGEventCreateScrollWheelEvent(person_hand(), kCGScrollEventUnitPixel, 2, dy, dx);
    if (!e) return 0;
    CGEventSetFlags(e, person_flags(flags));
    CGEventPost(kCGHIDEventTap, e);
    CFRelease(e);
    return 1;
}
// Letters go in as they are, whatever keyboard this computer has.
int zoop_hand_text(const char *utf8) {
    @autoreleasepool {
        NSString *text = [NSString stringWithUTF8String:utf8 ?: ""];
        if (!text.length || !AXIsProcessTrusted()) return 0;
        for (NSUInteger at = 0; at < text.length;) {
            NSRange r = [text rangeOfComposedCharacterSequencesForRange:NSMakeRange(at, MIN((NSUInteger)16, text.length - at))];
            UniChar part[64];
            NSUInteger n = MIN(r.length, (NSUInteger)64);
            [text getCharacters:part range:NSMakeRange(at, n)];
            for (int down = 1; down >= 0; down--) {
                CGEventRef e = CGEventCreateKeyboardEvent(person_hand(), 0, down);
                if (!e) return 0;
                CGEventKeyboardSetUnicodeString(e, n, part);
                CGEventSetFlags(e, 0);
                CGEventPost(kCGSessionEventTap, e);
                CFRelease(e);
            }
            at += n;
        }
        return 1;
    }
}
// What is selected in the app in front. Never from a private box.
char *zoop_hand_selected(void) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return NULL;
        AXUIElementRef all = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(all, 0.5);
        id box = person_attr(all, kAXFocusedUIElementAttribute);
        CFRelease(all);
        if (!person_is(box)) return NULL;
        AXUIElementRef e = (__bridge AXUIElementRef)box;
        AXUIElementSetMessagingTimeout(e, 0.5);
        if ([person_attr(e, kAXSubroleAttribute) isEqual:(__bridge id)kAXSecureTextFieldSubrole]) return NULL;
        id text = person_attr(e, kAXSelectedTextAttribute);
        if (![text isKindOfClass:NSString.class] || ![text length]) {
            // The page of a browser says it in another way.
            id range = person_attr(e, CFSTR("AXSelectedTextMarkerRange"));
            CFTypeRef found = NULL;
            if (!range || AXUIElementCopyParameterizedAttributeValue(e, CFSTR("AXStringForTextMarkerRange"), (__bridge CFTypeRef)range, &found) != kAXErrorSuccess) return NULL;
            text = CFBridgingRelease(found);
        }
        return [text isKindOfClass:NSString.class] && [text length] ? strdup([text UTF8String] ?: "") : NULL;
    }
}
