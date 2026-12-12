// BOUCHAUD_VISUELS_COMPAT_V1 : le strict necessaire de l'API Windows pour
// compiler les sources BouchaudVisuels SANS LES MODIFIER (third_party/visuels/src).
// Les fonctions de fenetres sont inertes : sur Bouchaud, le bureau place les
// surfaces ; seuls le temps, la langue et les fichiers de reglages comptent.
#pragma once
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <cstdarg>
#include <cwchar>
#include <cwctype>
#include <string>

typedef int BOOL;
typedef uint8_t BYTE;
typedef uint16_t WORD;
typedef uint32_t DWORD, UINT, ULONG, UINT32;
typedef uint64_t ULONGLONG, UINT64, DWORD64;
typedef int32_t LONG, HRESULT, INT, INT32;
typedef int64_t LONGLONG;
typedef float FLOAT;
typedef wchar_t WCHAR;
typedef wchar_t* LPWSTR;
typedef wchar_t* PWSTR;
typedef const wchar_t* LPCWSTR;
typedef void* LPVOID;
typedef void* HANDLE;
// L'enumeration de dossiers de Windows : sans objet (les icones sont lues une a une).
struct WIN32_FIND_DATAW { wchar_t cFileName[260]; };
#define INVALID_HANDLE_VALUE ((HANDLE)(long long)-1)
inline HANDLE FindFirstFileW(const wchar_t*, WIN32_FIND_DATAW*) { return INVALID_HANDLE_VALUE; }
inline int FindNextFileW(HANDLE, WIN32_FIND_DATAW*) { return 0; }
inline int FindClose(HANDLE) { return 1; }
typedef intptr_t LPARAM, LRESULT, LONG_PTR, INT_PTR;
typedef uintptr_t WPARAM, UINT_PTR, ULONG_PTR, DWORD_PTR;
typedef size_t SIZE_T;
#define BOUCHAUD_HANDLE(n) struct n##__; typedef n##__* n
BOUCHAUD_HANDLE(HWND); BOUCHAUD_HANDLE(HDC); BOUCHAUD_HANDLE(HBITMAP); BOUCHAUD_HANDLE(HINSTANCE);
BOUCHAUD_HANDLE(HMONITOR); BOUCHAUD_HANDLE(HICON); BOUCHAUD_HANDLE(HMENU); BOUCHAUD_HANDLE(HCURSOR);
BOUCHAUD_HANDLE(HBRUSH); BOUCHAUD_HANDLE(HRGN); BOUCHAUD_HANDLE(HKEY); BOUCHAUD_HANDLE(HWINEVENTHOOK);
BOUCHAUD_HANDLE(HGDIOBJ); BOUCHAUD_HANDLE(HFONT); BOUCHAUD_HANDLE(HHOOK); BOUCHAUD_HANDLE(HDROP);
typedef HINSTANCE HMODULE;
#define TRUE 1
#define FALSE 0
#define MAX_PATH 260
#define CALLBACK
#define WINAPI
#define S_OK 0
#define E_FAIL ((HRESULT)0x80004005)
#define SUCCEEDED(h) ((HRESULT)(h) >= 0)
#define FAILED(h) ((HRESULT)(h) < 0)
#define ARRAYSIZE(a) (sizeof(a) / sizeof((a)[0]))
#define LOWORD(l) ((WORD)((uintptr_t)(l) & 0xffff))
#define HIWORD(l) ((WORD)(((uintptr_t)(l) >> 16) & 0xffff))
#define __stdcall
#define __uuidof(t) 0
#define IID_PPV_ARGS(p) 0, (void**)(p)

struct POINT { LONG x, y; };
struct SIZE { LONG cx, cy; };
struct RECT { LONG left, top, right, bottom; };
struct GUID { uint32_t a; uint16_t b, c; uint8_t d[8]; };
typedef GUID IID, KNOWNFOLDERID;
struct SYSTEMTIME { WORD wYear, wMonth, wDayOfWeek, wDay, wHour, wMinute, wSecond, wMilliseconds; };
struct FILETIME { DWORD dwLowDateTime, dwHighDateTime; };
struct DYNAMIC_TIME_ZONE_INFORMATION { LONG Bias; WCHAR StandardName[32]; SYSTEMTIME StandardDate; LONG StandardBias; WCHAR DaylightName[32]; SYSTEMTIME DaylightDate; LONG DaylightBias; WCHAR TimeZoneKeyName[128]; BOOL DynamicDaylightTimeDisabled; };
#define TIME_ZONE_ID_INVALID ((DWORD)0xffffffff)
struct MONITORINFO { DWORD cbSize; RECT rcMonitor, rcWork; DWORD dwFlags; };
struct MSG { HWND hwnd; UINT message; WPARAM wParam; LPARAM lParam; DWORD time; POINT pt; };
typedef LRESULT (*WNDPROC)(HWND, UINT, WPARAM, LPARAM);
struct WNDCLASSW { UINT style; WNDPROC lpfnWndProc; int cbClsExtra, cbWndExtra; HINSTANCE hInstance; HICON hIcon; HCURSOR hCursor; HBRUSH hbrBackground; LPCWSTR lpszMenuName, lpszClassName; };

// ---- temps (compat.cpp)
void GetLocalTime(SYSTEMTIME*);
void GetSystemTime(SYSTEMTIME*);
BOOL SystemTimeToFileTime(const SYSTEMTIME*, FILETIME*);
BOOL FileTimeToSystemTime(const FILETIME*, SYSTEMTIME*);
DWORD GetDynamicTimeZoneInformation(DYNAMIC_TIME_ZONE_INFORMATION*);
DWORD EnumDynamicTimeZoneInformation(DWORD, DYNAMIC_TIME_ZONE_INFORMATION*);
BOOL SystemTimeToTzSpecificLocalTimeEx(const DYNAMIC_TIME_ZONE_INFORMATION*, const SYSTEMTIME*, SYSTEMTIME*);
DWORD GetTickCount();
ULONGLONG GetTickCount64();

// ---- langue (compat.cpp)
typedef DWORD LCTYPE;
#define LOCALE_SDAYNAME1 0x2A
#define LOCALE_SABBREVDAYNAME1 0x31
#define LOCALE_SSHORTESTDAYNAME1 0x60
#define LOCALE_SMONTHNAME1 0x38
#define LOCALE_SABBREVMONTHNAME1 0x44
#define LOCALE_SDECIMAL 0x0E
int GetLocaleInfoEx(LPCWSTR, LCTYPE, LPWSTR, int);
int GetDateFormatEx(LPCWSTR, DWORD, const SYSTEMTIME*, LPCWSTR, LPWSTR, int, LPCWSTR);
int GetUserDefaultGeoName(LPWSTR, int);
DWORD GetEnvironmentVariableW(LPCWSTR, LPWSTR, DWORD);
DWORD GetFileAttributesW(LPCWSTR);
#define INVALID_FILE_ATTRIBUTES ((DWORD)0xffffffff)
DWORD GetModuleFileNameW(HMODULE, LPWSTR, DWORD);
int _wfopen_s(FILE**, const wchar_t*, const wchar_t*);
int _wcsicmp(const wchar_t*, const wchar_t*);
int _wcsnicmp(const wchar_t*, const wchar_t*, size_t);
// MSVC : `%s` designe une chaine LARGE dans les formats larges.
int bouchaud_vswprintf(wchar_t*, size_t, const wchar_t*, va_list);
template <size_t N> int swprintf_s(wchar_t (&b)[N], const wchar_t* f, ...) {
    va_list a; va_start(a, f); int n = bouchaud_vswprintf(b, N, f, a); va_end(a); return n;
}
inline int swprintf_s(wchar_t* b, size_t n, const wchar_t* f, ...) {
    va_list a; va_start(a, f); int r = bouchaud_vswprintf(b, n, f, a); va_end(a); return r;
}
inline int _wtoi(const wchar_t* s) { return (int)wcstol(s, nullptr, 10); }
inline double _wtof(const wchar_t* s) { return wcstod(s, nullptr); }

// ---- fenetres : inertes
#define WM_APP 0x8000
#define WM_TIMER 0x0113
#define WM_PAINT 0x000F
#define WM_DESTROY 0x0002
#define WM_LBUTTONDOWN 0x0201
#define WM_LBUTTONUP 0x0202
#define WM_MOUSEMOVE 0x0200
#define WM_RBUTTONUP 0x0205
#define WM_CAPTURECHANGED 0x0215
#define WM_SETTINGCHANGE 0x001A
#define WM_DISPLAYCHANGE 0x007E
#define WM_MOUSEACTIVATE 0x0021
#define WM_WINDOWPOSCHANGING 0x0046
#define WM_DPICHANGED 0x02E0
#define WM_SETCURSOR 0x0020
#define WM_TIMECHANGE 0x001E
#define MA_NOACTIVATE 3
#define WS_POPUP 0x80000000u
#define WS_VISIBLE 0x10000000u
#define WS_EX_TOOLWINDOW 0x00000080u
#define WS_EX_NOACTIVATE 0x08000000u
#define WS_EX_NOREDIRECTIONBITMAP 0x00200000u
#define WS_EX_LAYERED 0x00080000u
#define WS_EX_TRANSPARENT 0x00000020u
#define WS_EX_TOPMOST 0x00000008u
#define SWP_NOSIZE 1
#define SWP_NOMOVE 2
#define SWP_NOZORDER 4
#define SWP_NOACTIVATE 0x10
#define SWP_SHOWWINDOW 0x40
#define SWP_HIDEWINDOW 0x80
#define SW_HIDE 0
#define SW_SHOWNA 8
#define SW_SHOWNOACTIVATE 4
#define HWND_BOTTOM ((HWND)1)
#define HWND_TOP ((HWND)0)
#define HWND_TOPMOST ((HWND)-1)
#define HWND_NOTOPMOST ((HWND)-2)
#define GW_HWNDNEXT 2
#define GW_HWNDPREV 3
#define GW_CHILD 5
#define SM_CXDRAG 68
#define SM_CYDRAG 69
#define MONITOR_DEFAULTTONEAREST 2
#define MONITOR_DEFAULTTOPRIMARY 1
#define IDC_ARROW ((LPCWSTR)32512)
#define LWA_ALPHA 2
#define EVENT_SYSTEM_FOREGROUND 3
#define WINEVENT_OUTOFCONTEXT 0
#define GWLP_HWNDPARENT (-8)
typedef void (*WINEVENTPROC)(HWINEVENTHOOK, DWORD, HWND, LONG, LONG, DWORD, DWORD);
inline BOOL ShowWindow(HWND, int) { return 1; }
inline BOOL SetWindowPos(HWND, HWND, int, int, int, int, UINT) { return 1; }
inline HWND CreateWindowExW(DWORD, LPCWSTR, LPCWSTR, DWORD, int, int, int, int, HWND, HMENU, HINSTANCE, void*) { return nullptr; }
inline BOOL DestroyWindow(HWND) { return 1; }
inline BOOL IsWindowVisible(HWND) { return 1; }
inline HWND GetWindow(HWND, UINT) { return nullptr; }
inline HWND GetTopWindow(HWND) { return nullptr; }
inline BOOL GetWindowRect(HWND, RECT* r) { *r = {}; return 0; }
inline BOOL GetCursorPos(POINT* p) { *p = {}; return 0; }
inline HWND GetCapture() { return nullptr; }
inline HWND SetCapture(HWND) { return nullptr; }
inline BOOL ReleaseCapture() { return 1; }
inline int GetClassNameW(HWND, LPWSTR b, int n) { if (n) b[0] = 0; return 0; }
inline UINT_PTR SetTimer(HWND, UINT_PTR i, UINT, void*) { return i; }
inline BOOL KillTimer(HWND, UINT_PTR) { return 1; }
inline BOOL PostMessageW(HWND, UINT, WPARAM, LPARAM) { return 1; }
inline LRESULT SendMessageW(HWND, UINT, WPARAM, LPARAM) { return 0; }
inline LRESULT DefWindowProcW(HWND, UINT, WPARAM, LPARAM) { return 0; }
inline HWINEVENTHOOK SetWinEventHook(DWORD, DWORD, HMODULE, WINEVENTPROC, DWORD, DWORD, DWORD) { return nullptr; }
inline BOOL SetLayeredWindowAttributes(HWND, DWORD, BYTE, DWORD) { return 1; }
inline BOOL SetForegroundWindow(HWND) { return 1; }
inline HWND GetForegroundWindow() { return nullptr; }
inline int GetSystemMetrics(int) { return 4; }
inline HMONITOR MonitorFromWindow(HWND, DWORD) { return nullptr; }
inline HMONITOR MonitorFromPoint(POINT, DWORD) { return nullptr; }
inline BOOL GetMonitorInfoW(HMONITOR, MONITORINFO* m) { m->rcMonitor = m->rcWork = { 0, 0, 1920, 1080 }; return 1; }
inline DWORD GetWindowThreadProcessId(HWND, DWORD*) { return 0; }
inline DWORD GetCurrentThreadId() { return 1; }
inline HCURSOR LoadCursorW(HINSTANCE, LPCWSTR) { return nullptr; }
inline WORD RegisterClassW(const WNDCLASSW*) { return 1; }
inline HINSTANCE GetModuleHandleW(LPCWSTR) { return nullptr; }
inline HRESULT CoInitializeEx(void*, DWORD) { return S_OK; }
inline void CoUninitialize() {}
inline void CoTaskMemFree(void*) {}
inline void Sleep(DWORD) {}
#define COINIT_MULTITHREADED 0

// ---- le reste de ce que les en-tetes communs de BouchaudVisuels nomment : inerte
typedef DWORD COLORREF;
typedef const GUID& REFIID;
typedef const GUID& REFGUID;
struct COPYDATASTRUCT { ULONG_PTR dwData; DWORD cbData; void* lpData; };
#define SW_SHOWNORMAL 1
#define SW_RESTORE 9
#define WM_SYSCOMMAND 0x0112
#define WM_COPYDATA 0x004A
#define SC_RESTORE 0xF120
#define VK_MENU 0x12
#define KEYEVENTF_KEYUP 2
#define E_POINTER ((HRESULT)0x80004003)
#define LOCALE_NAME_USER_DEFAULT nullptr
#define LOCALE_IMEASURE 0x0D
#define LOCALE_RETURN_NUMBER 0x20000000
#define LCMAP_UPPERCASE 0x200
inline HINSTANCE ShellExecuteW(HWND, LPCWSTR, LPCWSTR, LPCWSTR, LPCWSTR, int) { return nullptr; }
int LCMapStringEx(LPCWSTR, DWORD, LPCWSTR, int, LPWSTR, int, void*, void*, LPARAM);
inline BOOL IsIconic(HWND) { return 0; }
inline void keybd_event(BYTE, BYTE, DWORD, ULONG_PTR) {}
// ---- dossiers connus
inline const GUID FOLDERID_RoamingAppData{};
inline HRESULT SHGetKnownFolderPath(const GUID&, DWORD, HANDLE, PWSTR* p) { *p = nullptr; return E_FAIL; }
// ---- WinHTTP : pas de reseau par ce chemin (la meteo est servie par un cache)
typedef void* HINTERNET;
typedef WORD INTERNET_PORT;
#define WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY 4
#define WINHTTP_ACCESS_TYPE_DEFAULT_PROXY 0
#define WINHTTP_NO_PROXY_NAME nullptr
#define WINHTTP_NO_PROXY_BYPASS nullptr
#define WINHTTP_NO_REFERER nullptr
#define WINHTTP_DEFAULT_ACCEPT_TYPES nullptr
#define WINHTTP_NO_ADDITIONAL_HEADERS nullptr
#define WINHTTP_NO_REQUEST_DATA nullptr
#define WINHTTP_NO_HEADER_INDEX nullptr
#define WINHTTP_HEADER_NAME_BY_INDEX nullptr
#define INTERNET_DEFAULT_HTTPS_PORT 443
#define WINHTTP_FLAG_SECURE 0x00800000
#define WINHTTP_QUERY_STATUS_CODE 19
#define WINHTTP_QUERY_FLAG_NUMBER 0x20000000
inline HINTERNET WinHttpOpen(LPCWSTR, DWORD, LPCWSTR, LPCWSTR, DWORD) { return nullptr; }
inline HINTERNET WinHttpConnect(HINTERNET, LPCWSTR, INTERNET_PORT, DWORD) { return nullptr; }
inline HINTERNET WinHttpOpenRequest(HINTERNET, LPCWSTR, LPCWSTR, LPCWSTR, LPCWSTR, LPCWSTR*, DWORD) { return nullptr; }
inline BOOL WinHttpSetTimeouts(HINTERNET, int, int, int, int) { return 0; }
inline BOOL WinHttpSendRequest(HINTERNET, LPCWSTR, DWORD, void*, DWORD, DWORD, DWORD_PTR) { return 0; }
inline BOOL WinHttpReceiveResponse(HINTERNET, void*) { return 0; }
inline BOOL WinHttpQueryHeaders(HINTERNET, DWORD, LPCWSTR, void*, DWORD*, DWORD*) { return 0; }
inline BOOL WinHttpQueryDataAvailable(HINTERNET, DWORD*) { return 0; }
inline BOOL WinHttpReadData(HINTERNET, void*, DWORD, DWORD*) { return 0; }
inline BOOL WinHttpCloseHandle(HINTERNET) { return 1; }
#define ERROR_SUCCESS 0
inline int wcscpy_s(wchar_t* d, size_t n, const wchar_t* s) { if (!n) return 1; wcsncpy(d, s, n - 1); d[n - 1] = 0; return 0; }
template <size_t N> int wcscpy_s(wchar_t (&d)[N], const wchar_t* s) { return wcscpy_s(d, N, s); }
// MSVC : les formats numeriques de swscanf_s sans taille sont ceux de swscanf.
#define swscanf_s swscanf
typedef void* HDWP;
inline HDWP BeginDeferWindowPos(int) { return nullptr; }
inline HDWP DeferWindowPos(HDWP d, HWND, HWND, int, int, int, int, UINT) { return d; }
inline BOOL EndDeferWindowPos(HDWP) { return 1; }
inline BOOL AttachThreadInput(DWORD, DWORD, BOOL) { return 1; }
struct PAINTSTRUCT { HDC hdc; BOOL fErase; RECT rcPaint; };
inline HDC BeginPaint(HWND, PAINTSTRUCT*) { return nullptr; }
inline BOOL EndPaint(HWND, const PAINTSTRUCT*) { return 1; }
struct WINDOWPOS { HWND hwnd, hwndInsertAfter; int x, y, cx, cy; UINT flags; };
#define OBJID_WINDOW 0
#define SPI_SETWORKAREA 0x2F
inline BOOL EqualRect(const RECT* a, const RECT* b) { return !memcmp(a, b, sizeof(RECT)); }
#define DWMWA_TRANSITIONS_FORCEDISABLED 3
#define DWMWA_EXCLUDED_FROM_PEEK 12
#define DWMWA_CLOAK 13
#define DWMWA_CLOAKED 14
#define DWMWA_USE_IMMERSIVE_DARK_MODE 20
#define DWMWA_WINDOW_CORNER_PREFERENCE 33
inline HRESULT DwmSetWindowAttribute(HWND, DWORD, const void*, DWORD) { return S_OK; }
inline HRESULT DwmGetWindowAttribute(HWND, DWORD, void*, DWORD) { return E_FAIL; }
#include <ctime>

// L'horloge fine de Windows, sur l'horloge monotone (nanosecondes).
union LARGE_INTEGER { long long QuadPart; };
typedef ULONGLONG* PULONGLONG;
inline int QueryPerformanceFrequency(LARGE_INTEGER* f) { f->QuadPart = 1000000000LL; return 1; }
inline int QueryPerformanceCounter(LARGE_INTEGER* c) { timespec t; clock_gettime(CLOCK_MONOTONIC, &t); c->QuadPart = t.tv_sec * 1000000000LL + t.tv_nsec; return 1; }
inline void* GetProcAddress(void*, const char*) { return nullptr; }

// Ce que la fenetre des Reglages de BouchaudVisuels demande a Windows pour ses fichiers
// et sa fenetre. La fenetre est celle de Bouchaud : sa taille vient d'elle.
struct IUnknown { virtual ~IUnknown() {} };
struct IDropTarget;
struct WIN32_FILE_ATTRIBUTE_DATA { FILETIME ftLastWriteTime; DWORD nFileSizeLow; };
#define GetFileExInfoStandard 0
inline BOOL GetFileAttributesExW(const wchar_t*, int, WIN32_FILE_ATTRIBUTE_DATA*) { return 0; }
inline long CompareFileTime(const FILETIME* a, const FILETIME* b) { return memcmp(a, b, sizeof *a); }
#define MOVEFILE_REPLACE_EXISTING 1
inline BOOL DeleteFileW(const wchar_t*) { return 0; }
inline BOOL MoveFileExW(const wchar_t*, const wchar_t*, DWORD) { return 0; }
#define HKEY_CURRENT_USER nullptr
#define RRF_RT_REG_DWORD 0
inline long RegGetValueW(const void*, const wchar_t*, const wchar_t*, DWORD, DWORD*, void*, DWORD*) { return 1; }
inline BOOL InvalidateRect(HWND, const RECT*, BOOL) { return 1; }
inline int bouchaud_fenetre_largeur = 800, bouchaud_fenetre_hauteur = 600;
inline BOOL GetClientRect(HWND, RECT* r) { *r = { 0, 0, bouchaud_fenetre_largeur, bouchaud_fenetre_hauteur }; return 1; }
