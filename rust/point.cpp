#define _WIN32_WINNT 0x0A00
#define NTDDI_VERSION 0x0A000003
#include <wchar.h>
// Native x64 implementation of the PairkitePoint interface. Only report
// physical presence. Never inspect a key code or install an input hook.
#include <windows.h>
#include <uiautomation.h>
#include <stdio.h>
#include <stdint.h>
#include <errno.h>
#include <limits.h>

static LRESULT CALLBACK observe(HWND window, UINT message, WPARAM w, LPARAM l) {
    if (message == WM_INPUT) {
        RAWINPUTHEADER header{};
        UINT size = sizeof(header);
        auto handle = reinterpret_cast<HRAWINPUT>(l);
        if (GetRawInputData(handle, RID_HEADER, &header, &size, sizeof(header)) == sizeof(header)
                && header.hDevice) {
            if (header.dwType == RIM_TYPEKEYBOARD) puts("key");
            if (header.dwType == RIM_TYPEMOUSE) {
                RAWINPUT raw{};
                size = sizeof(raw);
                if (GetRawInputData(handle, RID_INPUT, &raw, &size, sizeof(header)) == sizeof(raw)
                        && (raw.data.mouse.usButtonFlags & 0x0d55)) puts("pointer");
            }
            fflush(stdout);
        }
    }
    return DefWindowProcW(window, message, w, l);
}
static DWORD WINAPI parent(void*) {
    char byte;
    DWORD count;
    ReadFile(GetStdHandle(STD_INPUT_HANDLE), &byte, 1, &count, nullptr);
    ExitProcess(0);
}
static int presence() {
    WNDCLASSW cls{};
    cls.lpfnWndProc = observe;
    cls.hInstance = GetModuleHandleW(nullptr);
    cls.lpszClassName = L"ZoopPresence";
    if (!RegisterClassW(&cls)) return 1;
    HWND window = CreateWindowW(cls.lpszClassName, L"", 0, 0, 0, 0, 0, HWND_MESSAGE,
                                nullptr, cls.hInstance, nullptr);
    RAWINPUTDEVICE devices[] = {{1, 2, RIDEV_INPUTSINK, window},{1, 6, RIDEV_INPUTSINK, window}};
    if (!window || !RegisterRawInputDevices(devices, 2, sizeof(devices[0]))) return 1;
    HANDLE thread = CreateThread(nullptr, 0, parent, nullptr, 0, nullptr);
    if (!thread) return 1;
    CloseHandle(thread);
    puts("ready");
    fflush(stdout);
    MSG msg{};
    while (GetMessageW(&msg, nullptr, 0, 0) > 0) DispatchMessageW(&msg);
    return 0;
}
static bool matches(HWND window, DWORD pid, POINT p) {
    DWORD owner = 0;
    wchar_t cls[256];
    return GetForegroundWindow() == window && GetWindowThreadProcessId(window, &owner)
        && owner == pid && GetAncestor(WindowFromPoint(p), GA_ROOT) == window
        && GetClassNameW(window, cls, 256) && wcscmp(cls, L"#32770") != 0;
}
static bool visibleField(DWORD pid) {
    if (FAILED(CoInitializeEx(nullptr, COINIT_MULTITHREADED))) return false;
    IUIAutomation* ui = nullptr;
    IUIAutomationElement* field = nullptr;
    BOOL password = TRUE;
    int owner = 0;
    bool ok = SUCCEEDED(CoCreateInstance(CLSID_CUIAutomation, nullptr, CLSCTX_INPROC_SERVER,
                     IID_PPV_ARGS(&ui))) && ui && SUCCEEDED(ui->GetFocusedElement(&field)) && field
        && SUCCEEDED(field->get_CurrentIsPassword(&password)) && !password
        && SUCCEEDED(field->get_CurrentProcessId(&owner)) && DWORD(owner) == pid;
    if (field) field->Release();
    if (ui) ui->Release();
    CoUninitialize();
    return ok;
}
int wmain(int argc, wchar_t** argv) {
    if (argc == 2 && !wcscmp(argv[1], L"--presence")) return presence();
    auto mode=[&](const wchar_t* s){return argc>5 && !wcscmp(argv[5],s);};
    if (argc!=5 && !(argc==6 && (mode(L"1") || mode(L"right") || mode(L"double") || mode(L"hover")))
        && !(argc==10 && mode(L"drop")) && !(argc==8 && (mode(L"drag") || mode(L"take")))) return 1;
    long long args[4];
    for (int i=0; i<4; ++i) {
        wchar_t* end;
        errno=0;
        args[i]=wcstoll(argv[i+1], &end, 10);
        if (errno || end==argv[i+1] || *end || (i<2 && args[i]<=0)
            || (i && (args[i]<INT_MIN || args[i]>INT_MAX))) return 1;
    }
    HWND window = reinterpret_cast<HWND>(args[0]);
    DWORD pid = DWORD(args[1]);
    POINT p{LONG(args[2]), LONG(args[3])}, client=p, actual{};
    wchar_t text[256];
    int length=0;
    if (mode(L"1")) {
        char input[1025];
        int bytes=int(fread(input,1,sizeof(input),stdin));
        if (bytes<=0 || bytes>1024 || ferror(stdin)) return 1;
        length=MultiByteToWideChar(CP_UTF8,MB_ERR_INVALID_CHARS,input,bytes,text,256);
        if (!length) return 1;
        for(int i=0;i<length;++i) if(text[i]<32 || text[i]==127) return 1;
    }
    if (!SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)) return 1;
    RECT bounds{};
    if (!GetClientRect(window,&bounds) || !matches(window,pid,p)
        || !ScreenToClient(window,&client) || !PtInRect(&bounds,client)) return 5;
    auto unchanged=[&]{ return GetCursorPos(&actual) && actual.x==p.x && actual.y==p.y && matches(window,pid,p); };
    if (!SetCursorPos(p.x,p.y) || !unchanged()) return 6;
    if(mode(L"hover")) return 0;
    // A thing is picked up with a small move to the side (4 steps): a list takes a pointer that
    // goes straight up or down for one that selects more. A line that is drawn starts at once.
    const int aside=mode(L"drop")||mode(L"take")?4:0;
    const bool carry=aside||mode(L"drag");
    if(carry) Sleep(65);
    INPUT clicks[22]{};
    UINT count=carry?18+aside:mode(L"double")?4:2;
    clicks[0].mi.dwFlags=mode(L"right")?MOUSEEVENTF_RIGHTDOWN:MOUSEEVENTF_LEFTDOWN;
    clicks[count-1].mi.dwFlags=mode(L"right")?MOUSEEVENTF_RIGHTUP:MOUSEEVENTF_LEFTUP;
    if(count==4){ clicks[1]=clicks[3]; clicks[2]=clicks[0]; }
    if(carry){
        wchar_t *a,*b;
        errno=0;
        long x=wcstol(argv[6],&a,10),y=wcstol(argv[7],&b,10);
        if(errno||*a||*b||a==argv[6]||b==argv[7]||(x==p.x&&y==p.y))return 1;
        if(mode(L"drop")){
            HWND dest=reinterpret_cast<HWND>(wcstoull(argv[8],&a,10));
            DWORD destpid=wcstoul(argv[9],&b,10),owner=0;
            wchar_t cls[256]; POINT end{x,y}; RECT area{};
            if(errno||*a||*b||!dest||dest==window||!destpid||
               GetAncestor(WindowFromPoint(end),GA_ROOT)!=dest||!GetWindowThreadProcessId(dest,&owner)||owner!=destpid||
               !GetClassNameW(dest,cls,256)||!wcscmp(cls,L"#32770")||!GetClientRect(dest,&area)||
               !ScreenToClient(dest,&end)||!PtInRect(&area,end))return 5;
        }
        int left=GetSystemMetrics(SM_XVIRTUALSCREEN),top=GetSystemMetrics(SM_YVIRTUALSCREEN);
        int width=GetSystemMetrics(SM_CXVIRTUALSCREEN),height=GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if(width<=0||height<=0)return 5;
        POINT right{p.x+12,p.y},start=p;
        const int side=matches(window,pid,right)?3:-3;
        start.x+=side*aside;
        for(int i=1;i<=16+aside;i++){
            const int on=i-aside;
            POINT next{on<=0?p.x+side*i:LONG(start.x+(int64_t(x)-start.x)*on/16),
                       on<=0?p.y:LONG(start.y+(int64_t(y)-start.y)*on/16)},local=next;
            if(!mode(L"drop")&&(!matches(window,pid,next)||!ScreenToClient(window,&local)||!PtInRect(&bounds,local)))return 5;
            auto& m=clicks[i].mi;
            m.dwFlags=MOUSEEVENTF_MOVE|MOUSEEVENTF_MOVE_NOCOALESCE|MOUSEEVENTF_ABSOLUTE|MOUSEEVENTF_VIRTUALDESK;
            m.dx=LONG(((int64_t(next.x)-left)*65536+32768)/width);
            m.dy=LONG(((int64_t(next.y)-top)*65536+32768)/height);
        }
        // It lets go at that place, wherever the person moved the mouse meanwhile.
        auto& last=clicks[count-1].mi;
        last=clicks[count-2].mi;
        last.dwFlags|=MOUSEEVENTF_LEFTUP;
    }
    if(!unchanged()) return 7;
    if(carry){
        // As fast as a hand: what is under the pointer has to notice it, at the start, on the way
        // and at the end. The button never stays down.
        for(UINT i=0;i<count;i++){
            // A slow window has to see that something stays over it before it can take it.
            if(i==count-1){
                Sleep(200);
                SendInput(1,&clicks[i-1],sizeof(INPUT));
                Sleep(200);
            }
            if(SendInput(1,&clicks[i],sizeof(INPUT))!=1){
                SendInput(1,&clicks[count-1],sizeof(INPUT));
                return 7;
            }
            Sleep(i?12:90);
        }
        return 0;
    }
    if(count==4){
        // As fast as a hand: some lists take two clicks at one moment for one.
        for(UINT i=0;i<count;i++){
            // The first click can open something there, and the person can move the pointer.
            if(i==2&&!unchanged()) return 0;
            if(SendInput(1,&clicks[i],sizeof(INPUT))!=1) return 7;
            Sleep(i%2?70:25);
        }
        return 0;
    }
    if(SendInput(count,clicks,sizeof(INPUT))!=count) return 7;
    if (!length) return 0;
    Sleep(100);
    if (!visibleField(pid) || !unchanged()) return 8;
    INPUT keys[512]{};
    for(int i=0;i<length*2;i++) {
        keys[i].type=INPUT_KEYBOARD;
        keys[i].ki.wScan=text[i/2];
        keys[i].ki.dwFlags=KEYEVENTF_UNICODE | (i%2 ? KEYEVENTF_KEYUP : 0);
    }
    return SendInput(length*2,keys,sizeof(INPUT))==UINT(length*2) ? 0 : 9;
}
