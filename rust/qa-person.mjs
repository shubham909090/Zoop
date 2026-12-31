// A person at a throwaway computer: a real mouse and keyboard, as far as every app can tell.
// Never on a computer somebody uses.
import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const win = process.platform === 'win32';
// 0x5A4F4F50 is the mark of a person who works from another computer. A test has no real hardware, and
// Zoop takes nobody else's events for a person's.
const MAC = String.raw`#import <Cocoa/Cocoa.h>
static CGEventSourceRef src; static BOOL down;
static void post(CGEventRef e) { if (e) { CGEventPost(kCGHIDEventTap, e); CFRelease(e); } usleep(15000); }
static void mouse(CGEventType t, double x, double y, int b, int n) { CGEventRef e = CGEventCreateMouseEvent(src, t, CGPointMake(x, y), b); CGEventSetIntegerValueField(e, kCGMouseEventClickState, n); post(e); }
static void key(int code, CGEventFlags f) { for (int d = 1; d >= 0; d--) { CGEventRef e = CGEventCreateKeyboardEvent(src, code, d); CGEventSetFlags(e, f); post(e); } }
static id attr(AXUIElementRef e, CFStringRef n) { CFTypeRef v = 0; return AXUIElementCopyAttributeValue(e, n, &v) ? nil : CFBridgingRelease(v); }
static NSString *look(AXUIElementRef e, NSString *name, int depth, int *left) {
  if (depth > 45 || --*left < 0) return nil;
  for (id n in @[(__bridge id)kAXTitleAttribute, (__bridge id)kAXDescriptionAttribute]) if ([attr(e, (__bridge CFStringRef)n) isEqual:name]) {
    id p = attr(e, kAXPositionAttribute), z = attr(e, kAXSizeAttribute); CGPoint at; CGSize s;
    if (p && z && AXValueGetValue((__bridge AXValueRef)p, kAXValueTypeCGPoint, &at) && AXValueGetValue((__bridge AXValueRef)z, kAXValueTypeCGSize, &s) && s.width > 1)
      return [NSString stringWithFormat:@"%.0f %.0f %.0f %.0f", at.x, at.y, s.width, s.height];
  }
  id kids = attr(e, depth ? kAXChildrenAttribute : kAXWindowsAttribute);
  if ([kids isKindOfClass:NSArray.class]) for (id k in kids) { NSString *f = look((__bridge AXUIElementRef)k, name, depth + 1, left); if (f) return f; }
  return nil;
}
static NSString *find(NSString *name) {
  for (NSRunningApplication *a in NSWorkspace.sharedWorkspace.runningApplications) {
    if (a.activationPolicy == NSApplicationActivationPolicyProhibited) continue;
    AXUIElementRef e = AXUIElementCreateApplication(a.processIdentifier); AXUIElementSetMessagingTimeout(e, 2);
    int left = 6000; NSString *f = look(e, name, 0, &left); CFRelease(e); if (f) return f;
  }
  return AXIsProcessTrusted() ? @"none" : @"none, and no Accessibility";
}
static NSString *place(CGPoint at, CGSize size, NSString *title) {
  for (NSRunningApplication *a in NSWorkspace.sharedWorkspace.runningApplications) {
    if (a.activationPolicy != NSApplicationActivationPolicyRegular) continue;
    AXUIElementRef e = AXUIElementCreateApplication(a.processIdentifier); AXUIElementSetMessagingTimeout(e, 2);
    NSArray *wins = attr(e, kAXWindowsAttribute); CFRelease(e);
    for (id w in wins) if ([attr((__bridge AXUIElementRef)w, kAXTitleAttribute) rangeOfString:title].length) {
      id p = CFBridgingRelease(AXValueCreate(kAXValueTypeCGPoint, &at)), z = CFBridgingRelease(AXValueCreate(kAXValueTypeCGSize, &size));
      AXUIElementSetAttributeValue((__bridge AXUIElementRef)w, kAXPositionAttribute, (__bridge CFTypeRef)p);
      AXUIElementSetAttributeValue((__bridge AXUIElementRef)w, kAXSizeAttribute, (__bridge CFTypeRef)z);
      return @"ok";
    }
  }
  return @"none";
}
static NSString *run(NSArray<NSString *> *a, NSString *rest) {
  NSString *c = a[0]; double x = a.count > 1 ? a[1].doubleValue : 0, y = a.count > 2 ? a[2].doubleValue : 0; int n = a.count > 3 ? a[3].intValue : 1;
  if ([c isEqual:@"move"]) mouse(down ? kCGEventLeftMouseDragged : kCGEventMouseMoved, x, y, 0, 0);
  else if ([c isEqual:@"click"]) { mouse(kCGEventMouseMoved, x, y, 0, 0); usleep(80000); for (int i = 1; i <= n; i++) { mouse(kCGEventLeftMouseDown, x, y, 0, i); mouse(kCGEventLeftMouseUp, x, y, 0, i); } }
  else if ([c isEqual:@"right"]) { mouse(kCGEventMouseMoved, x, y, 0, 0); usleep(80000); mouse(kCGEventRightMouseDown, x, y, 1, 1); mouse(kCGEventRightMouseUp, x, y, 1, 1); }
  else if ([c isEqual:@"down"]) { mouse(kCGEventMouseMoved, x, y, 0, 0); usleep(80000); down = YES; mouse(kCGEventLeftMouseDown, x, y, 0, 1); }
  else if ([c isEqual:@"up"]) { down = NO; mouse(kCGEventLeftMouseUp, x, y, 0, 1); }
  else if ([c isEqual:@"wheel"]) post(CGEventCreateScrollWheelEvent(src, kCGScrollEventUnitLine, 1, (int)x));
  else if ([c isEqual:@"text"]) { for (NSUInteger i = 0; i < rest.length; i++) { UniChar u = [rest characterAtIndex:i]; for (int d = 1; d >= 0; d--) { CGEventRef e = CGEventCreateKeyboardEvent(src, 0, d); CGEventSetFlags(e, 0); CGEventKeyboardSetUnicodeString(e, 1, &u); post(e); } } }
  else if ([c isEqual:@"key"]) {
    NSDictionary *codes = @{@"a":@0,@"s":@1,@"c":@8,@"v":@9,@"z":@6,@"n":@45,@"j":@38,@"return":@36,@"escape":@53,@"tab":@48,@"left":@123,@"right":@124,@"down":@125,@"up":@126,@"end":@119,@"home":@115};
    CGEventFlags f = 0; NSArray *p = [a[1] componentsSeparatedByString:@"+"];
    for (NSString *m in p) f |= [m isEqual:@"cmd"] ? kCGEventFlagMaskCommand : [m isEqual:@"shift"] ? kCGEventFlagMaskShift : [m isEqual:@"alt"] ? kCGEventFlagMaskAlternate : [m isEqual:@"ctrl"] ? kCGEventFlagMaskControl : 0;
    key([codes[p.lastObject] intValue], f);
  }
  else if ([c isEqual:@"screen"]) { CGRect r = CGDisplayBounds(CGMainDisplayID()); return [NSString stringWithFormat:@"0 0 %.0f %.0f", r.size.width, r.size.height]; }
  else if ([c isEqual:@"window"]) {
    for (NSDictionary *w in CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, 0))) {
      NSString *says = [NSString stringWithFormat:@"%@ %@", w[(id)kCGWindowOwnerName], w[(id)kCGWindowName]]; CGRect r;
      if ([w[(id)kCGWindowLayer] intValue] == 0 && [says rangeOfString:rest].length && CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)w[(id)kCGWindowBounds], &r) && r.size.height > 100)
        return [NSString stringWithFormat:@"%.0f %.0f %.0f %.0f", r.origin.x, r.origin.y, r.size.width, r.size.height];
    }
    return @"none";
  }
  else if ([c isEqual:@"place"]) return place(CGPointMake(x, y), CGSizeMake(a[3].doubleValue, a[4].doubleValue), [[a subarrayWithRange:NSMakeRange(5, a.count - 5)] componentsJoinedByString:@" "]);
  else if ([c isEqual:@"find"]) return find(rest);
  else return @"what?";
  return @"ok";
}
int main(void) { @autoreleasepool {
  src = CGEventSourceCreate(kCGEventSourceStateHIDSystemState); CGEventSourceSetUserData(src, 0x5A4F4F50);
  char line[4096];
  while (fgets(line, sizeof line, stdin)) { @autoreleasepool {
    NSString *s = [[NSString stringWithUTF8String:line] stringByTrimmingCharactersInSet:NSCharacterSet.newlineCharacterSet];
    NSRange sp = [s rangeOfString:@" "]; NSString *rest = sp.length ? [s substringFromIndex:sp.location + 1] : @"";
    puts(run([s componentsSeparatedByString:@" "], rest).UTF8String); fflush(stdout);
  } }
} return 0; }`;
const WINDOWS = String.raw`$ErrorActionPreference = 'Stop'
[Console]::InputEncoding = [Text.Encoding]::UTF8; [Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type @'
using System; using System.Text; using System.Threading; using System.Runtime.InteropServices;
public static class P {
  [StructLayout(LayoutKind.Sequential)] public struct MI { public int dx, dy; public uint data, flags, time; public UIntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct KI { public ushort vk, scan; public uint flags, time; public UIntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] public struct U { [FieldOffset(0)] public MI mi; [FieldOffset(0)] public KI ki; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public U u; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int x, y; }
  [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] static extern uint MapVirtualKey(uint c, uint t);
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int n);
  static readonly UIntPtr Hand = (UIntPtr)0x5A4F4F50;
  static void M(uint f, double x, double y, int data) {
    var i = new INPUT[1]; i[0].type = 0;
    i[0].u.mi = new MI { dx = (int)((x * 65536 + 32768) / GetSystemMetrics(0)), dy = (int)((y * 65536 + 32768) / GetSystemMetrics(1)), data = unchecked((uint)data), flags = f | 0x8000 | (data == 0 ? 1u : 0u), extra = Hand };
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT))); Thread.Sleep(15);
  }
  static void K(ushort vk, ushort scan, uint f) {
    var i = new INPUT[1]; i[0].type = 1; i[0].u.ki = new KI { vk = vk, scan = scan, flags = f, extra = Hand };
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT))); Thread.Sleep(15);
  }
  public static void Move(double x, double y) { M(0, x, y, 0); }
  public static void Click(double x, double y, int n) { M(0, x, y, 0); Thread.Sleep(80); for (int i = 0; i < n; i++) { M(2, x, y, 0); M(4, x, y, 0); } }
  public static void Right(double x, double y) { M(0, x, y, 0); Thread.Sleep(80); M(8, x, y, 0); M(16, x, y, 0); }
  public static void Down(double x, double y) { M(0, x, y, 0); Thread.Sleep(80); M(2, x, y, 0); }
  public static void Up(double x, double y) { M(4, x, y, 0); }
  public static void Wheel(int n) { M(0x800, 0, 0, n * 120); }
  public static void Text(string s) { foreach (char c in s) { K(0, c, 4); K(0, c, 6); } }
  static ushort Code(string k) {
    switch (k) { case "return": return 13; case "escape": return 27; case "tab": return 9; case "left": return 37; case "up": return 38; case "right": return 39; case "down": return 40; case "end": return 35; case "home": return 36; case "f8": return 119; case "ctrl": return 17; case "shift": return 16; case "alt": return 18; default: return (ushort)char.ToUpper(k[0]); }
  }
  public static void Key(string s) {
    var p = s.Split('+');
    foreach (var k in p) K(Code(k), (ushort)MapVirtualKey(Code(k), 0), Code(k) >= 35 && Code(k) <= 40 ? 1u : 0u);
    Array.Reverse(p);
    foreach (var k in p) K(Code(k), (ushort)MapVirtualKey(Code(k), 0), Code(k) >= 35 && Code(k) <= 40 ? 3u : 2u);
  }
  static IntPtr Find(string title) {
    var found = IntPtr.Zero;
    EnumWindows((h, l) => { var s = new StringBuilder(300); GetWindowText(h, s, 300); if (IsWindowVisible(h) && s.ToString().Contains(title)) { found = h; return false; } return true; }, IntPtr.Zero);
    return found;
  }
  public static string Window(string title) {
    var h = Find(title); if (h == IntPtr.Zero) return "none";
    RECT r; GetClientRect(h, out r); var p = new POINT(); ClientToScreen(h, ref p);
    return p.x + " " + p.y + " " + (r.r - r.l) + " " + (r.b - r.t);
  }
  public static string Place(int x, int y, int w, int t, string title) { var h = Find(title); if (h == IntPtr.Zero) return "none"; ShowWindow(h, 9); MoveWindow(h, x, y, w, t, true); return "ok"; }
  public static string Screen() { return "0 0 " + GetSystemMetrics(0) + " " + GetSystemMetrics(1); }
}
'@
[void][P]::SetProcessDPIAware()
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
function Find($name) {
  $A = [System.Windows.Automation.AutomationElement]; $T = [System.Windows.Automation.TreeScope]
  $is = New-Object System.Windows.Automation.PropertyCondition $A::NameProperty, $name
  foreach ($w in $A::RootElement.FindAll($T::Children, [System.Windows.Automation.Condition]::TrueCondition)) {
    try { foreach ($e in $w.FindAll($T::Descendants, $is)) { $r = $e.Current.BoundingRectangle
      if (!$r.IsEmpty -and $r.Width -gt 1 -and !$e.Current.IsOffscreen -and $e.Current.ControlType.ProgrammaticName -ne 'ControlType.Text') { return "$([int]$r.X) $([int]$r.Y) $([int]$r.Width) $([int]$r.Height)" } } } catch { }
  }
  'none'
}
while ($null -ne ($line = [Console]::In.ReadLine())) {
  $a = $line -split ' '; $rest = if ($line.Contains(' ')) { $line.Substring($line.IndexOf(' ') + 1) } else { '' }; $out = 'ok'
  switch ($a[0]) {
    'move' { [P]::Move($a[1], $a[2]) } 'click' { [P]::Click($a[1], $a[2], $(if ($a[3]) { $a[3] } else { 1 })) } 'right' { [P]::Right($a[1], $a[2]) }
    'down' { [P]::Down($a[1], $a[2]) } 'up' { [P]::Up($a[1], $a[2]) } 'wheel' { [P]::Wheel($a[1]) } 'text' { [P]::Text($rest) } 'key' { [P]::Key($a[1]) }
    'screen' { $out = [P]::Screen() } 'window' { $out = [P]::Window($rest) } 'place' { $out = [P]::Place($a[1], $a[2], $a[3], $a[4], ($a[5..99] -join ' ')) } 'find' { $out = Find $rest } default { $out = 'what?' }
  }
  [Console]::Out.WriteLine($out); [Console]::Out.Flush()
}`;

/** person('click', 200, 300), person('text', 'Hello'), person('key', 'cmd+s'), person('window', 'title'). */
export function open() {
  const box = mkdtempSync(join(tmpdir(), 'zoop-person-'));
  let p;
  if (win) {
    writeFileSync(join(box, 'person.ps1'), '\ufeff' + WINDOWS);
    p = spawn('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(box, 'person.ps1')], { stdio: ['pipe', 'pipe', 'inherit'] });
  } else {
    writeFileSync(join(box, 'person.m'), MAC);
    execFileSync('clang', ['-fobjc-arc', '-framework', 'Cocoa', '-o', join(box, 'person'), join(box, 'person.m')]);
    p = spawn(join(box, 'person'), [], { stdio: ['pipe', 'pipe', 'inherit'] });
  }
  let buf = '';
  const waiting = [];
  p.stdout.setEncoding('utf8').on('data', (d) => { buf += d; for (let i; (i = buf.indexOf('\n')) >= 0;) { waiting.shift()?.(buf.slice(0, i).trim()); buf = buf.slice(i + 1); } });
  const person = (...words) => new Promise((ok, no) => {
    const late = setTimeout(() => no(Error(`the person could not ${words[0]}`)), 60_000);
    waiting.push((out) => { clearTimeout(late); out === 'what?' ? no(Error(`no such step: ${words[0]}`)) : ok(out); });
    p.stdin.write(words.join(' ') + '\n');
  });
  person.end = () => p.stdin.end();
  /** Where the button, box or picture with this name is: left, top, width and height. */
  person.find = async (name, seconds = 20) => {
    for (const t = Date.now(); ; await new Promise((ok) => setTimeout(ok, 500))) {
      const out = await person('find', name);
      if (!out.startsWith('none')) return out.split(' ').map(Number);
      if (Date.now() - t > seconds * 1000) throw Error(`"${name}" is not on the screen (${out})`);
    }
  };
  person.press = async (name, times = 1) => { const [x, y, w, h] = await person.find(name); return person('click', Math.round(x + w / 2), Math.round(y + h / 2), times); };
  /** Left, top, width and height of a window with these words in its title. On Windows without its frame. */
  person.place = async (title) => { const out = await person('window', title); return out === 'none' ? undefined : out.split(' ').map(Number); };
  return person;
}
