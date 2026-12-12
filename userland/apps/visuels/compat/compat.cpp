// BOUCHAUD_VISUELS_COMPAT_V1 : le temps, la langue et les formats, comme
// Windows les rend a BouchaudVisuels.
#include <windows.h>
#include <algorithm>
#include <ctime>
#include <sys/time.h>
#include <sys/stat.h>

namespace {
const long long EPOQUE_1601 = 11644473600LL;  // secondes de 1601 a 1970

void remplit(SYSTEMTIME* s, const tm& t, int ms) {
    *s = { (WORD)(t.tm_year + 1900), (WORD)(t.tm_mon + 1), (WORD)t.tm_wday, (WORD)t.tm_mday, (WORD)t.tm_hour, (WORD)t.tm_min, (WORD)t.tm_sec, (WORD)ms };
}
time_t en_utc(const SYSTEMTIME* s) {
    tm t{}; t.tm_year = s->wYear - 1900; t.tm_mon = s->wMonth - 1; t.tm_mday = s->wDay;
    t.tm_hour = s->wHour; t.tm_min = s->wMinute; t.tm_sec = s->wSecond;
    return timegm(&t);
}

// Les fuseaux nommes par Windows, en regles POSIX (aucune base tzdata requise).
const struct { const wchar_t* cle; const char* tz; } FUSEAUX[] = {
    { L"Romance Standard Time", "CET-1CEST,M3.5.0,M10.5.0/3" },
    { L"W. Europe Standard Time", "CET-1CEST,M3.5.0,M10.5.0/3" },
    { L"GMT Standard Time", "GMT0BST,M3.5.0/1,M10.5.0" },
    { L"Pacific Standard Time", "PST8PDT,M3.2.0,M11.1.0" },
    { L"Eastern Standard Time", "EST5EDT,M3.2.0,M11.1.0" },
    { L"Central Standard Time", "CST6CDT,M3.2.0,M11.1.0" },
    { L"Tokyo Standard Time", "JST-9" },
    { L"China Standard Time", "CST-8" },
    { L"India Standard Time", "IST-5:30" },
    { L"AUS Eastern Standard Time", "AEST-10AEDT,M10.1.0,M4.1.0/3" },
    { L"E. South America Standard Time", "<-03>3" },
};
const char* regle(const wchar_t* cle) {
    for (auto& f : FUSEAUX) if (!wcscmp(f.cle, cle)) return f.tz;
    return nullptr;
}

const wchar_t* JOURS[] = { L"lundi", L"mardi", L"mercredi", L"jeudi", L"vendredi", L"samedi", L"dimanche" };
const wchar_t* JOURS_COURTS[] = { L"lun.", L"mar.", L"mer.", L"jeu.", L"ven.", L"sam.", L"dim." };
const wchar_t* JOURS_INITIALES[] = { L"L", L"M", L"M", L"J", L"V", L"S", L"D" };
const wchar_t* MOIS[] = { L"janvier", L"février", L"mars", L"avril", L"mai", L"juin", L"juillet", L"août", L"septembre", L"octobre", L"novembre", L"décembre" };
const wchar_t* MOIS_COURTS[] = { L"janv.", L"févr.", L"mars", L"avr.", L"mai", L"juin", L"juil.", L"août", L"sept.", L"oct.", L"nov.", L"déc." };

std::string utf8(const wchar_t* s) {
    std::string o;
    for (; *s; s++) {
        uint32_t c = *s;
        if (c == L'\\') c = '/';
        if (c < 0x80) o += (char)c;
        else if (c < 0x800) { o += (char)(0xC0 | c >> 6); o += (char)(0x80 | (c & 63)); }
        else { o += (char)(0xE0 | c >> 12); o += (char)(0x80 | ((c >> 6) & 63)); o += (char)(0x80 | (c & 63)); }
    }
    return o;
}
}  // namespace

void GetSystemTime(SYSTEMTIME* s) {
    timeval v; gettimeofday(&v, nullptr); time_t t = v.tv_sec; tm r; gmtime_r(&t, &r); remplit(s, r, v.tv_usec / 1000);
}
void GetLocalTime(SYSTEMTIME* s) {
    timeval v; gettimeofday(&v, nullptr); time_t t = v.tv_sec; tm r; localtime_r(&t, &r); remplit(s, r, v.tv_usec / 1000);
}
BOOL SystemTimeToFileTime(const SYSTEMTIME* s, FILETIME* f) {
    uint64_t v = (uint64_t)((long long)en_utc(s) + EPOQUE_1601) * 10000000ULL + s->wMilliseconds * 10000ULL;
    f->dwLowDateTime = (DWORD)v; f->dwHighDateTime = (DWORD)(v >> 32); return 1;
}
BOOL FileTimeToSystemTime(const FILETIME* f, SYSTEMTIME* s) {
    uint64_t v = (uint64_t)f->dwHighDateTime << 32 | f->dwLowDateTime;
    time_t t = (time_t)((long long)(v / 10000000ULL) - EPOQUE_1601); tm r; gmtime_r(&t, &r); remplit(s, r, (v / 10000) % 1000); return 1;
}
DWORD GetTickCount() { timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (DWORD)(t.tv_sec * 1000 + t.tv_nsec / 1000000); }
ULONGLONG GetTickCount64() { timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (ULONGLONG)t.tv_sec * 1000 + t.tv_nsec / 1000000; }
DWORD GetDynamicTimeZoneInformation(DYNAMIC_TIME_ZONE_INFORMATION* d) {
    *d = {}; wcscpy_s(d->TimeZoneKeyName, L"Romance Standard Time"); return 0;
}
DWORD EnumDynamicTimeZoneInformation(DWORD i, DYNAMIC_TIME_ZONE_INFORMATION* d) {
    if (i >= ARRAYSIZE(FUSEAUX)) return 259;  // plus d'element
    *d = {}; wcscpy_s(d->TimeZoneKeyName, FUSEAUX[i].cle); return ERROR_SUCCESS;
}
BOOL SystemTimeToTzSpecificLocalTimeEx(const DYNAMIC_TIME_ZONE_INFORMATION* d, const SYSTEMTIME* utc, SYSTEMTIME* out) {
    const char* r = regle(d->TimeZoneKeyName);
    if (!r) return 0;
    const char* avant = getenv("TZ");
    std::string garde = avant ? avant : "";
    setenv("TZ", r, 1); tzset();
    time_t t = en_utc(utc); tm l; localtime_r(&t, &l);
    if (avant) setenv("TZ", garde.c_str(), 1); else unsetenv("TZ");
    tzset();
    remplit(out, l, utc->wMilliseconds); return 1;
}

int GetLocaleInfoEx(LPCWSTR, LCTYPE type, LPWSTR b, int n) {
    const wchar_t* s = L"";
    if (type >= LOCALE_SDAYNAME1 && type < LOCALE_SDAYNAME1 + 7) s = JOURS[type - LOCALE_SDAYNAME1];
    else if (type >= LOCALE_SABBREVDAYNAME1 && type < LOCALE_SABBREVDAYNAME1 + 7) s = JOURS_COURTS[type - LOCALE_SABBREVDAYNAME1];
    else if (type >= LOCALE_SSHORTESTDAYNAME1 && type < LOCALE_SSHORTESTDAYNAME1 + 7) s = JOURS_INITIALES[type - LOCALE_SSHORTESTDAYNAME1];
    else if (type >= LOCALE_SMONTHNAME1 && type < LOCALE_SMONTHNAME1 + 12) s = MOIS[type - LOCALE_SMONTHNAME1];
    else if (type >= LOCALE_SABBREVMONTHNAME1 && type < LOCALE_SABBREVMONTHNAME1 + 12) s = MOIS_COURTS[type - LOCALE_SABBREVMONTHNAME1];
    else return 0;
    wcscpy_s(b, n, s); return (int)wcslen(b) + 1;
}
int GetDateFormatEx(LPCWSTR, DWORD, const SYSTEMTIME* t, LPCWSTR m, LPWSTR b, int n, LPCWSTR) {
    std::wstring o;
    for (size_t i = 0; m[i];) {
        if (m[i] == L'\'') { for (i++; m[i] && m[i] != L'\''; i++) o += m[i]; if (m[i]) i++; continue; }
        size_t k = 1; while (m[i + k] == m[i]) k++;
        wchar_t deux[8];
        if (m[i] == L'd') {
            if (k >= 4) o += JOURS[(t->wDayOfWeek + 6) % 7];
            else if (k == 3) o += JOURS_COURTS[(t->wDayOfWeek + 6) % 7];
            else { swprintf(deux, 8, k == 2 ? L"%02d" : L"%d", t->wDay); o += deux; }
        } else if (m[i] == L'M') {
            if (k >= 4) o += MOIS[t->wMonth - 1];
            else if (k == 3) o += MOIS_COURTS[t->wMonth - 1];
            else { swprintf(deux, 8, k == 2 ? L"%02d" : L"%d", t->wMonth); o += deux; }
        } else if (m[i] == L'y') { swprintf(deux, 8, L"%d", t->wYear); o += deux; }
        else o.append(k, m[i]);
        i += k;
    }
    wcscpy_s(b, n, o.c_str()); return (int)wcslen(b) + 1;
}
int GetUserDefaultGeoName(LPWSTR b, int n) { wcscpy_s(b, n, L"FR"); return 3; }
int LCMapStringEx(LPCWSTR, DWORD, LPCWSTR s, int n, LPWSTR d, int, void*, void*, LPARAM) {
    for (int i = 0; i < n; i++) d[i] = (wchar_t)((s[i] >= 0xE0 && s[i] <= 0xFE && s[i] != 0xF7) ? s[i] - 32 : towupper(s[i]));
    return n;
}
// Le dossier de reglages : APPDATA/Shell/ajustes.txt, sous $VISUELS_DONNEES.
DWORD GetEnvironmentVariableW(LPCWSTR nom, LPWSTR b, DWORD n) {
    if (wcscmp(nom, L"APPDATA")) return 0;
    const char* v = getenv("VISUELS_DONNEES");
    if (!v) return 0;
    std::wstring w(v, v + strlen(v)); wcscpy_s(b, n, w.c_str()); return (DWORD)w.size();
}
DWORD GetFileAttributesW(LPCWSTR p) { struct stat s; return stat(utf8(p).c_str(), &s) ? INVALID_FILE_ATTRIBUTES : 0x80; }
DWORD GetModuleFileNameW(HMODULE, LPWSTR b, DWORD n) { wcscpy_s(b, n, L"/usr/libexec/visuels/Shell"); return (DWORD)wcslen(b); }
int _wfopen_s(FILE** f, const wchar_t* chemin, const wchar_t* mode) {
    std::string m = utf8(mode);
    m = m.substr(0, m.find(','));  // « r, ccs=UTF-8 » : l'encodage vient de la locale
    *f = fopen(utf8(chemin).c_str(), m.c_str());
    return *f ? 0 : 1;
}
int _wcsicmp(const wchar_t* a, const wchar_t* b) { return wcscasecmp(a, b); }
int _wcsnicmp(const wchar_t* a, const wchar_t* b, size_t n) { return wcsncasecmp(a, b, n); }
int bouchaud_vswprintf(wchar_t* b, size_t n, const wchar_t* f, va_list a) {
    std::wstring g;
    for (const wchar_t* p = f; *p; p++) {
        g += *p;
        if (*p != L'%') continue;
        if (p[1] == L'%') { g += *++p; continue; }
        while (p[1] && wcschr(L"-+ #0123456789.*", p[1])) g += *++p;
        if (p[1] == L's' || p[1] == L'c') g += L'l';  // MSVC : large par defaut
    }
    int r = vswprintf(b, n, g.c_str(), a);
    if (r < 0 && n) b[n - 1] = 0;
    return r;
}
