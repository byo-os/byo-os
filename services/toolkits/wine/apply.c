/* Has Wine use a theme, and tells the programs that run in it. See ../TOOLKITS.md.
 *
 *   apply.exe <theme.msstyles> <light or dark> <accent as rrggbb> <font> <DPI, or 0 to leave it>
 */
#include <windows.h>
#include <stdlib.h>
#include <wchar.h>

typedef HRESULT(WINAPI *OpenThemeFile)(LPCWSTR, LPCWSTR, LPCWSTR, HANDLE *, DWORD);
typedef HRESULT(WINAPI *ApplyTheme)(HANDLE, char *, HWND);

static void number(const WCHAR *key, const WCHAR *name, DWORD value)
{
    RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_DWORD, &value, sizeof(value));
}

int wmain(int count, WCHAR **args)
{
    if (count != 6)
        return 2;
    const DWORD is_light = !wcscmp(args[2], L"light");
    const DWORD rgb = wcstoul(args[3], NULL, 16), dpi = wcstoul(args[5], NULL, 10);
    const DWORD bgr = (rgb & 0xff) << 16 | (rgb & 0xff00) | rgb >> 16;

    /* Newer apps ask for these, directly or with functions such as ShouldAppsUseDarkMode. */
    const WCHAR *themes = L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
    number(themes, L"AppsUseLightTheme", is_light);
    number(themes, L"SystemUsesLightTheme", is_light);
    number(L"Software\\Microsoft\\Windows\\DWM", L"AccentColor", 0xff000000 | bgr);
    number(L"Software\\Microsoft\\Windows\\DWM", L"ColorizationColor", 0xff000000 | rgb);
    if (dpi)
        number(L"Control Panel\\Desktop", L"LogPixels", dpi);
    /* We tell people about crashes, and show what is written about them. Some may want its dialog. */
    const WCHAR *debugger = L"Software\\Wine\\WineDbg", *dialog = L"ShowCrashDialog";
    if (RegGetValueW(HKEY_CURRENT_USER, debugger, dialog, RRF_RT_ANY, NULL, NULL, NULL))
        number(debugger, dialog, 0);
    /* The font of Windows, which nobody else has, and that of older dialogs */
    const DWORD size = (wcslen(args[4]) + 1) * sizeof(WCHAR);
    RegSetKeyValueW(HKEY_CURRENT_USER, L"Software\\Wine\\Fonts\\Replacements", L"Segoe UI", REG_SZ,
                    args[4], size);
    const WCHAR *others = L"Software\\Microsoft\\Windows NT\\CurrentVersion\\FontSubstitutes";
    RegSetKeyValueW(HKEY_LOCAL_MACHINE, others, L"MS Shell Dlg", REG_SZ, args[4], size);
    RegSetKeyValueW(HKEY_LOCAL_MACHINE, others, L"MS Shell Dlg 2", REG_SZ, args[4], size);

    /* What the settings of Windows use. They have no names, only numbers. */
    HMODULE uxtheme = LoadLibraryW(L"uxtheme.dll");
    OpenThemeFile open = (OpenThemeFile)(void *)GetProcAddress(uxtheme, (LPCSTR)2);
    ApplyTheme apply = (ApplyTheme)(void *)GetProcAddress(uxtheme, (LPCSTR)4);
    HANDLE theme = NULL;
    if (!open || !apply || FAILED(open(args[1], NULL, NULL, &theme, 0)))
        return 1;
    char option[] = "0";
    HRESULT result = apply(theme, option, NULL);
    SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, (LPARAM)L"ImmersiveColorSet",
                        SMTO_ABORTIFHUNG, 1000, NULL);
    return FAILED(result);
}
