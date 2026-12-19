#include <windows.h>
#include <wchar.h>

int foreground(unsigned char *name, unsigned capacity, unsigned *idle) {
    HDESK desktop = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    if (!desktop) return 1;
    WCHAR desk[128];
    DWORD needed;
    BOOL ok = GetUserObjectInformationW(desktop, UOI_NAME, desk, sizeof(desk), &needed);
    CloseDesktop(desktop);
    if (!ok || _wcsicmp(desk, L"Default") != 0) return 1;
    LASTINPUTINFO last = { sizeof(last), 0 };
    if (!GetLastInputInfo(&last)) return -1;
    *idle = GetTickCount() - last.dwTime;
    HWND window = GetForegroundWindow();
    DWORD pid = 0;
    if (!window || !GetWindowThreadProcessId(window, &pid)) return 2;
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!process) return 2;
    WCHAR path[32768];
    DWORD size = ARRAYSIZE(path);
    ok = QueryFullProcessImageNameW(process, 0, path, &size);
    CloseHandle(process);
    if (!ok) return 2;
    WCHAR *base = wcsrchr(path, L'\\');
    if (!base) return 2;
    ++base;
    WCHAR *ext = wcsrchr(base, L'.');
    if (ext && !_wcsicmp(ext, L".exe")) *ext = 0;
    return WideCharToMultiByte(CP_UTF8, 0, base, -1, (char *)name, (int)capacity, NULL, NULL) ? 0 : 2;
}
