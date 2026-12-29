// Static click-through windows on the GUI thread. No interaction or capture.
#include <windows.h>
static HWND frames[80];
static int count;
static void panel(int x,int y,int w,int h,int opacity) {
    if(count>=80) return;
    HWND f=CreateWindowExW(WS_EX_NOACTIVATE|WS_EX_TRANSPARENT|WS_EX_TOOLWINDOW|WS_EX_LAYERED|WS_EX_TOPMOST,
        L"STATIC",L"",WS_POPUP|SS_BLACKRECT,x,y,w,h,NULL,NULL,GetModuleHandleW(NULL),NULL);
    if(!f) return;
    if(!SetLayeredWindowAttributes(f,0,(BYTE)opacity,LWA_ALPHA)) {DestroyWindow(f);return;}
    frames[count++]=f;
    ShowWindow(f,SW_SHOWNOACTIVATE);
}
static BOOL CALLBACK monitor(HMONITOR m,HDC dc,LPRECT r,LPARAM data){
    (void)m;(void)dc;(void)data;
    int x=r->left,y=r->top,w=r->right-x,h=r->bottom-y;
    // Inside of the lines: a window as large as the screen makes Windows say that a full-screen app
    // runs, and then it holds back the notifications, and Zoop takes the person for busy.
    panel(x+3,y+3,w-6,h-6,14);
    panel(x,y,w,3,155);panel(x,r->bottom-3,w,3,155);
    panel(x,y,3,h,155);panel(r->right-3,y,3,h,155);
    return TRUE;
}
void zoop_overlay(int active,int refresh){
    if(active && !refresh && count) return;
    while(count) DestroyWindow(frames[--count]);
    if(active) EnumDisplayMonitors(NULL,NULL,monitor,0);
}
