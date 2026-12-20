#import <Cocoa/Cocoa.h>
#import <ApplicationServices/ApplicationServices.h>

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
int zoop_can_type(unsigned int pid, unsigned int wid) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || !pid || !wid) return 0;
        AXUIElementRef sys = AXUIElementCreateSystemWide();
        AXUIElementSetMessagingTimeout(sys, 0.4);
        id focused = zoop_attr(sys,kAXFocusedUIElementAttribute);
        CFRelease(sys);
        if (!focused || CFGetTypeID((__bridge CFTypeRef)focused)!=AXUIElementGetTypeID()) return 0;
        AXUIElementRef elem = (__bridge AXUIElementRef)focused;
        pid_t actual = 0;
        if (AXUIElementGetPid(elem,&actual)!=kAXErrorSuccess || actual!=(pid_t)pid) return 0;
        NSString *role = zoop_attr(elem,kAXRoleAttribute);
        NSString *sub = zoop_attr(elem,kAXSubroleAttribute);
        if (!role || [sub isEqual:@"AXSecureTextField"] || [role isEqual:@"AXSecureTextField"]) return 0;
        id win = zoop_attr(elem,kAXWindowAttribute);
        if (!win || CFGetTypeID((__bridge CFTypeRef)win)!=AXUIElementGetTypeID()) return 0;
        AXUIElementRef window = (__bridge AXUIElementRef)win;
        // Focus in the target's own sheet, popover or dialog (a Save panel, a chart
        // picker) is still this app: Escape, Return and Cmd+Shift+G must reach it.
        // A plain document window must be the exact target and on top.
        BOOL plain = ![zoop_attr(window,kAXModalAttribute) boolValue] &&
            [zoop_attr(window,kAXSubroleAttribute) isEqual:@"AXStandardWindow"];
        NSArray *rows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly|kCGWindowListExcludeDesktopElements,kCGNullWindowID));
        for (NSDictionary *item in rows) {
            if ([item[(id)kCGWindowLayer] intValue]!=0) continue;
            return (!plain || [item[(id)kCGWindowNumber] unsignedIntValue]==wid) &&
                   [item[(id)kCGWindowOwnerPID] unsignedIntValue]==pid &&
                   NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier==(pid_t)pid;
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
