import Cocoa
import ApplicationServices
import ScreenCaptureKit
import Vision

// Quit is an application request, never a process signal. Bind the displayed
// name and window owner again immediately before asking the app to quit.
if CommandLine.arguments.dropFirst().first == "--quit" {
    let args = CommandLine.arguments
    guard args.count == 5, let id = UInt32(args[2]), id > 0,
          let pid = Int32(args[3]), pid > 1, pid != getppid(),
          AXIsProcessTrusted(), let app = NSRunningApplication(processIdentifier: pid),
          app.activationPolicy == .regular, !app.isTerminated,
          let name = app.localizedName, name == args[4],
          let bundle = app.bundleIdentifier?.lowercased(),
          !["com.apple.finder","com.apple.systempreferences","com.apple.systemevents",
            "com.apple.securityagent","com.apple.loginwindow","com.apple.keychainaccess"].contains(bundle),
          !["zoop","pairkite","windowharbor"].contains(name.lowercased()),
          let rows = CGWindowListCopyWindowInfo(.optionIncludingWindow,id) as? [[String:Any]],
          rows.contains(where:{ ($0[kCGWindowNumber as String] as? UInt32)==id &&
              ($0[kCGWindowOwnerPID as String] as? Int32)==pid &&
              ($0[kCGWindowLayer as String] as? Int)==0 }),
          !app.isTerminated else { exit(2) }
    guard app.terminate() else { exit(3) }
    let deadline = Date().addingTimeInterval(2)
    while !app.isTerminated && Date() < deadline {
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
    }
    print(app.isTerminated ? "confirmed" : "pending")
    exit(0)
}

// The words that can be seen in one window, each with its place in it (in points, from the top left).
// The system's own reader runs here, on this computer, and the picture is gone with this process.
if CommandLine.arguments.dropFirst().first == "--words" {
    let args = CommandLine.arguments
    guard args.count == 4, let id = UInt32(args[2]), id > 0, let pid = Int32(args[3]), pid > 1,
          CGPreflightScreenCaptureAccess(),
          let rows = CGWindowListCopyWindowInfo(.optionIncludingWindow,id) as? [[String:Any]],
          let row = rows.first(where:{ ($0[kCGWindowNumber as String] as? UInt32)==id &&
              ($0[kCGWindowOwnerPID as String] as? Int32)==pid }),
          let place = row[kCGWindowBounds as String] as? NSDictionary,
          let bounds = CGRect(dictionaryRepresentation: place), bounds.width > 1, bounds.height > 1,
          let picture = picture(of: id, size: bounds.size) else { exit(2) }
    guard let lines = read(picture) else { exit(3) }
    var found: [[String:Any]] = []
    for (line, place) in lines.prefix(600) {
        guard let best = line.topCandidates(1).first, best.confidence >= 0.3 else { continue }
        // What stands apart in one line is not one thing: columns, or buttons next to each other.
        var part: [(String,CGRect)] = []
        func end() {
            guard let first = part.first else { return }
            let box = part.dropFirst().reduce(first.1) { $0.union($1.1) }
            let words = part.map { [$0.0, Int($0.1.minX), Int($0.1.width)] as [Any] }
            found.append(["text":part.map(\.0).joined(separator:" "),"words":words,
                "x":Int(box.minX),"y":Int(box.minY),"w":Int(box.width),"h":Int(box.height)])
            part = []
        }
        for word in best.string.split(separator:" ") {
            guard let at = (try? best.boundingBox(for: word.startIndex..<word.endIndex))?.boundingBox else { continue }
            let (wide, high) = (bounds.width * place.width, bounds.height * place.height)
            let box = CGRect(x:place.minX*bounds.width+at.minX*wide,y:place.minY*bounds.height+(1-at.maxY)*high,width:at.width*wide,height:at.height*high)
            if let last = part.last, box.minX - last.1.maxX > box.height * 0.9 { end() }
            part.append((String(word),box))
        }
        end()
    }
    let out: [String:Any] = ["x":Int(bounds.minX),"y":Int(bounds.minY),"width":Int(bounds.width),"height":Int(bounds.height),"items":found]
    FileHandle.standardOutput.write(try! JSONSerialization.data(withJSONObject: ["ok":true,"data":out]))
    exit(0)
}
// The system prepares its reader the first time a program uses it, and the first time at all on a
// computer that takes up to a minute. A small picture of our own does it.
if CommandLine.arguments.dropFirst().first == "--words-ready" {
    let size = CGSize(width: 480, height: 120)
    guard let page = CGContext(data: nil, width: 480, height: 120, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { exit(2) }
    page.setFillColor(.white)
    page.fill(CGRect(origin: .zero, size: size))
    page.textPosition = CGPoint(x: 20, y: 50)
    let words = NSAttributedString(string: "Zoop reads 123", attributes: [.font: NSFont.systemFont(ofSize: 32)])
    CTLineDraw(CTLineCreateWithAttributedString(words), page)
    guard let image = page.makeImage(), let lines = read(image), !lines.isEmpty else { exit(3) }
    exit(0)
}
/// The lines of a picture, each with the part of it that it was read in.
func read(_ picture: CGImage) -> [(VNRecognizedTextObservation, CGRect)]? {
    let whole = CGRect(x: 0, y: 0, width: 1, height: 1)
    guard let all = lines(in: picture) else { return nil }
    // Now and then the reader takes a picture for one that is upside down, and reads nonsense.
    func turned(_ line: VNRecognizedTextObservation) -> Bool { line.topLeft.x > line.topRight.x }
    let wrong = all.filter(turned).count
    guard wrong * 2 > all.count else { return all.filter { !turned($0) }.map { ($0, whole) } }
    let half = CGFloat(picture.height / 2)
    let parts = [CGRect(x: 0, y: 0, width: CGFloat(picture.width), height: half),
        CGRect(x: 0, y: half, width: CGFloat(picture.width), height: CGFloat(picture.height) - half)]
    return parts.flatMap { part -> [(VNRecognizedTextObservation, CGRect)] in
        let at = CGRect(x: 0, y: part.minY / CGFloat(picture.height), width: 1, height: part.height / CGFloat(picture.height))
        let found = picture.cropping(to: part).flatMap { lines(in: $0) } ?? []
        return found.filter { !turned($0) }.map { ($0, at) }
    }
}
func lines(in picture: CGImage) -> [VNRecognizedTextObservation]? {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    // Names, codes and numbers stay as they are.
    request.usesLanguageCorrection = false
    // The languages of the person here, and English. Trying all of them reads icons as Chinese.
    let known = (try? request.supportedRecognitionLanguages()) ?? []
    var wanted: [String] = []
    for own in Locale.preferredLanguages + ["en-US"] {
        let same = known.first { $0 == own } ?? known.first { $0.prefix(2) == own.prefix(2) }
        if let same, !wanted.contains(same) { wanted.append(same) }
    }
    if !wanted.isEmpty { request.recognitionLanguages = wanted }
    guard (try? VNImageRequestHandler(cgImage: picture).perform([request])) != nil else { return nil }
    return request.results ?? []
}
func picture(of id: CGWindowID, size: CGSize) -> CGImage? {
    // It needs no list of all windows first, and gives a window behind others too. The compiler
    // does not offer it any more.
    typealias Take = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
    if let found = dlsym(UnsafeMutableRawPointer(bitPattern: -2),"CGWindowListCreateImage") {
        let ignoreFraming: UInt32 = 1, best: UInt32 = 8, only = CGWindowListOption.optionIncludingWindow.rawValue
        if let image = unsafeBitCast(found, to: Take.self)(.null, only, id, ignoreFraming | best)?.takeRetainedValue(),
           image.width > 1 { return image }
    }
    guard #available(macOS 14.0, *) else { return nil }
    let done = DispatchSemaphore(value: 0)
    var taken: CGImage?
    SCShareableContent.getExcludingDesktopWindows(false, onScreenWindowsOnly: false) { all, _ in
        guard let window = all?.windows.first(where: { $0.windowID == id }) else { done.signal(); return }
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let how = SCStreamConfiguration()
        how.width = Int(size.width * CGFloat(filter.pointPixelScale))
        how.height = Int(size.height * CGFloat(filter.pointPixelScale))
        how.showsCursor = false
        SCScreenshotManager.captureImage(contentFilter: filter, configuration: how) { image, _ in
            taken = image
            done.signal()
        }
    }
    _ = done.wait(timeout: .now() + 4)
    return taken
}

// Observe hardware intent only. No characters, key codes or positions leave this process.
if CommandLine.arguments.dropFirst().first == "--presence" {
    guard AXIsProcessTrusted() else { exit(1) }
    _ = NSApplication.shared
    let output = FileHandle.standardOutput
    FileHandle.standardInput.readabilityHandler = { _ in exit(0) }
    guard let observer = NSEvent.addGlobalMonitorForEvents(matching:
            [.leftMouseDown, .rightMouseDown, .otherMouseDown, .scrollWheel, .keyDown], handler: { event in
        guard event.cgEvent?.getIntegerValueField(.eventSourceUnixProcessID) == 0 else { return }
        output.write(Data((event.type == .keyDown ? "key\n" : "pointer\n").utf8))
    }) else { exit(1) }
    output.write(Data("ready\n".utf8))
    withExtendedLifetime(observer) { NSApplication.shared.run() }
    exit(0)
}

// Never fetch the field value. If the target cannot be checked after
// activation, do not type into an unknown (possibly secure) field.
func safeField(_ owner: pid_t) -> Bool {
    var item:CFTypeRef?
    let system=AXUIElementCreateSystemWide()
    AXUIElementSetMessagingTimeout(system,0.4)
    guard AXUIElementCopyAttributeValue(system,kAXFocusedUIElementAttribute as CFString,&item) == .success,
          let item, CFGetTypeID(item)==AXUIElementGetTypeID() else {return false}
    let field=item as! AXUIElement
    var pid:pid_t=0
    guard AXUIElementGetPid(field,&pid) == .success && pid==owner else {return false}
    func attr(_ name:String)->String? {
        var v:CFTypeRef?
        guard AXUIElementCopyAttributeValue(field,name as CFString,&v) == .success else {return nil}
        return v as? String
    }
    guard let role=attr(kAXRoleAttribute),role != "AXSecureTextField",
          attr(kAXSubroleAttribute) != "AXSecureTextField" else {return false}
    return true
}

// One click, held as shortly as a hand holds it. macOS loses events of a program that ends right
// after it posted them: up to 1 click in 16, and the page saw neither the press nor the release.
func tap(_ down: CGEvent, _ up: CGEvent) {
    down.post(tap:.cghidEventTap)
    usleep(40000)
    up.post(tap:.cghidEventTap)
    usleep(60000)
}
// Read only public window metadata. The requested point must belong to the
// foremost, originally selected application, including when screens overlap.
func click() -> Bool {
    let raw = Array(CommandLine.arguments.dropFirst())
    let mode = raw.count > 4 ? raw[4] : "click"
    let expected = mode == "drop" ? 9 : mode == "drag" || mode == "take" ? 7 : mode == "click" ? 4 : 5
    guard raw.count == expected, ["1","click","hover","double","right","drag","take","drop"].contains(mode) else { return false }
    let args = raw.prefix(mode == "1" ? 5 : 4).compactMap { Int($0) }
    guard args.count == (mode == "1" ? 5 : 4) else { return false }
    guard (args.count == 4 || args.count == 5), args[0] > 0, args[1] > 0,
          AXIsProcessTrusted(), let app = NSWorkspace.shared.frontmostApplication,
          Int(app.processIdentifier) == args[1],
          let entries = CGWindowListCopyWindowInfo([.optionOnScreenOnly,.excludeDesktopElements],kCGNullWindowID) as? [[String:Any]] else {return false}
    var windows: [(Int,CGRect,Int,Int)] = []
    for entry in entries {
        guard let bounds = entry[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: bounds),
              let id = entry[kCGWindowNumber as String] as? Int,
              let pid = entry[kCGWindowOwnerPID as String] as? Int else {continue}
        windows.append((id,rect,pid,entry[kCGWindowLayer as String] as? Int ?? -1))
    }
    let point = CGPoint(x: args[2],y: args[3])
    // The Dock owns a screen-sized, click-through tracking window. Bounds
    // alone cannot tell what receives input. Verify the actual AX hit PID
    // and require the frontmost matching app window to be the shared one.
    var hit: AXUIElement?
    var hitPID: pid_t = 0
    guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(),Float(point.x),Float(point.y),&hit) == .success,
          let hit, AXUIElementGetPid(hit,&hitPID) == .success, hitPID == app.processIdentifier,
          windows.first(where: { ($0.3 == 0 || $0.2 == args[1]) && $0.1.contains(point) })?.0 == args[0],
          NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
          let down = CGEvent(mouseEventSource:nil, mouseType:.leftMouseDown,mouseCursorPosition:point,mouseButton:.left),
          let up = CGEvent(mouseEventSource:nil, mouseType:.leftMouseUp,mouseCursorPosition:point,mouseButton:.left) else {return false}
    // Cmd from a shortcut just before can still count as held. With it a click means something else.
    down.flags = []
    up.flags = []
    let units = args.count == 5 ? Array((String(data:FileHandle.standardInput.readDataToEndOfFile(),encoding:.utf8) ?? "").utf16) : []
    guard units.count <= 256, args.count == 4 || !units.isEmpty else { return false }
    func owns(_ p: CGPoint) -> Bool {
        var item: AXUIElement?
        var pid: pid_t = 0
        return windows.first(where: { ($0.3 == 0 || $0.2 == args[1]) && $0.1.contains(p) })?.0 == args[0]
            && AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(),Float(p.x),Float(p.y),&item) == .success
            && item != nil && AXUIElementGetPid(item!,&pid) == .success && pid == app.processIdentifier
            && NSWorkspace.shared.frontmostApplication?.processIdentifier == pid
    }
    if mode == "hover" {
        guard let move = CGEvent(mouseEventSource:nil,mouseType:.mouseMoved,mouseCursorPosition:point,mouseButton:.left) else {return false}
        move.flags = []
        move.post(tap:.cghidEventTap)
        usleep(60000)
        return true
    }
    if mode == "right" {
        guard let press = CGEvent(mouseEventSource:nil,mouseType:.rightMouseDown,mouseCursorPosition:point,mouseButton:.right),
              let release = CGEvent(mouseEventSource:nil,mouseType:.rightMouseUp,mouseCursorPosition:point,mouseButton:.right) else {return false}
        press.flags = []
        release.flags = []
        tap(press,release)
        return true
    }
    if mode == "drag" || mode == "take" || mode == "drop" {
        guard let x=Int32(raw[5]), let y=Int32(raw[6]) else { return false }
        let end=CGPoint(x:Int(x),y:Int(y))
        guard end != point else { return false }
        func validDestination()->Bool{
            if mode != "drop" { return owns(end) }
            var dest: AXUIElement?
            var pid: pid_t=0
            guard let id=Int(raw[7]),let target=Int32(raw[8]),id != args[0],target>0,
                  let window=windows.first(where: { ($0.3 == 0 || $0.2 == Int(target)) && $0.1.contains(end) }),
                  window.0==id,window.2==Int(target),window.3==0,
                  AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(),Float(x),Float(y),&dest) == .success,
                  let dest,AXUIElementGetPid(dest,&pid) == .success,pid==target,
                  NSRunningApplication(processIdentifier:pid)?.activationPolicy == .regular else { return false }
            var role:CFTypeRef?
            if AXUIElementCopyAttributeValue(dest,kAXSubroleAttribute as CFString,&role) == .success,
               (role as? String) == "AXSecureTextField" {return false}
            return true
        }
        guard validDestination() else {return false}
        // Preflight the path and allocate every event before pressing the button.
        var events=[down]
        var path:[CGPoint]=[]
        // A list takes a pointer that goes straight up or down for one that selects more rows.
        // A thing is picked up with a small move to the side. A line that is drawn starts at once.
        if mode != "drag" {
            let side:CGFloat = owns(CGPoint(x:point.x+12,y:point.y)) ? 3 : -3
            for i in 1...4 { path.append(CGPoint(x:point.x+side*CGFloat(i),y:point.y)) }
        }
        let start=path.last ?? point
        for i in 1...16 {
            let t=CGFloat(i)/16
            path.append(CGPoint(x:start.x+(end.x-start.x)*t,y:start.y+(end.y-start.y)*t))
        }
        for p in path {
            guard mode == "drop" || owns(p), let move=CGEvent(mouseEventSource:nil,mouseType:.leftMouseDragged,mouseCursorPosition:p,mouseButton:.left) else {return false}
            events.append(move)
        }
        // Give hover-triggered controls a chance to settle, then recheck
        // both endpoints before submitting the down/drag/up transaction.
        guard let hover=CGEvent(mouseEventSource:nil,mouseType:.mouseMoved,mouseCursorPosition:point,mouseButton:.left) else {return false}
        hover.flags = []
        hover.post(tap:.cghidEventTap)
        usleep(65000)
        guard validDestination(),owns(point),let release=CGEvent(mouseEventSource:nil,mouseType:.leftMouseUp,mouseCursorPosition:end,mouseButton:.left) else {return false}
        events.append(release)
        // As fast as a hand: what is under the pointer has to notice it, at the start, on the way
        // and at the end.
        for (i,event) in events.enumerated() {
            event.flags=[]
            if i == events.count-1 {
                usleep(90000)
                // A slow window has to see that something stays over it before it can take it.
                for _ in 0..<(mode == "drag" ? 0 : 8) { events[i-1].post(tap:.cghidEventTap); usleep(20000) }
            }
            event.post(tap:.cghidEventTap)
            usleep(i == 0 ? 90000 : i == events.count-1 ? 60000 : 12000)
        }
        return true
    }
    if mode == "double" {
        // As fast as a hand: some lists take two clicks at one moment for one.
        for count in 1...2 {
            for event in [down,up] {
                event.setIntegerValueField(.mouseEventClickState,value:Int64(count))
                event.post(tap:.cghidEventTap)
                usleep(event === down ? 25000 : 70000)
            }
        }
        return true
    }
    tap(down,up)
    if !units.isEmpty {
        Thread.sleep(forTimeInterval:0.10)
        var offset = 0
        while offset < units.count {
            var end = min(offset + 16, units.count)
            if end < units.count && (0xD800...0xDBFF).contains(units[end-1]) { end -= 1 }
            let chunk = Array(units[offset..<end])
            guard safeField(app.processIdentifier), NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
                  let now = CGWindowListCopyWindowInfo([.optionOnScreenOnly,.excludeDesktopElements],kCGNullWindowID) as? [[String:Any]],
                  let front = now.first(where:{ ($0[kCGWindowOwnerPID as String] as? Int)==args[1] && ($0[kCGWindowLayer as String] as? Int)==0 }),
                  (front[kCGWindowNumber as String] as? Int)==args[0],
                  let event = CGEvent(keyboardEventSource:nil,virtualKey:0,keyDown:true),
                  let release = CGEvent(keyboardEventSource:nil,virtualKey:0,keyDown:false) else {return false}
            event.flags = []
            event.keyboardSetUnicodeString(stringLength:chunk.count,unicodeString:chunk)
            event.postToPid(app.processIdentifier)
            release.postToPid(app.processIdentifier)
            offset = end
        }
    }
    return true
}
exit(click() ? 0 : 1)
