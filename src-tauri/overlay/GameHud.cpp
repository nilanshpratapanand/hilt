#define NOMINMAX
#define UNICODE
#define _UNICODE
#include <algorithm>
using std::max;
using std::min;
#include <cwctype>
#include <filesystem>
#include <fstream>
#include <memory>
#include <pdh.h>
#include <pdhmsg.h>
#include <set>
#include <shellapi.h>
#include <string>
#include <vector>
#include <windows.h>
#include <evntcons.h>
#include <evntrace.h>
#include <atomic>
#include <deque>
#include <mutex>
#include <thread>
#include <gdiplus.h>
#pragma comment(lib, "advapi32.lib") // event tracing (the FPS counter)

using namespace Gdiplus;
namespace fs = std::filesystem;
static constexpr UINT Control = WM_APP;
static HWND controller, hud;
static HANDLE desktop, owner;
static fs::path root, desktopExe;
// Default is the one-line pill (the original Zebar stats pill). "rings" is the pill with ring gauges and
// "card" is the larger dot-matrix card; both are optional.
static bool cardStyle = false, ringStyle = false, memoryCard = true, desktopEnabled = true, grid = false,
            thermals = true;
struct Item
{
    std::wstring label, value, sub;
    int percent = -1;
    bool clock = false;
    bool fps = false;
    std::wstring extra; // FPS tile only: the "1% low" line shown in the ring and card styles
    bool operator==(const Item &o) const
    {
        return label == o.label && value == o.value && sub == o.sub && percent == o.percent && clock == o.clock &&
               fps == o.fps && extra == o.extra;
    }
};
static std::vector<Item> items;
static std::wstring hiddenMetrics;
static bool visibleMetric(const std::wstring &name) { return hiddenMetrics.find(L"," + name + L",") == std::wstring::npos; }
static int memoryPercent = -1;
static std::wstring memoryValue;
static HMONITOR gameMonitor;
static std::wstring position = L"top-right", lastSignature;
static std::set<std::wstring> games, quiet;
static bool hudEnabled = true, forced = false, gaming = false, showInGame = true, useRtss = true;
static DWORD lastGamePid;
static ULONGLONG previewUntil, lastGame, nextConfig, nextSample, nextLaunch;
static unsigned pending;
static bool overlayHidden, shortcutReady;
static FILETIME configTime{};
static const wchar_t *controllerClass = L"HiltOverlayController";
static const wchar_t *desktopTitle = L"Hilt desktop controller";
static ULONG_PTR gdiToken;
static PrivateFontCollection *privateFonts;
static FontFamily *mono;
// CPU load needs two samples. Kept at file scope so it can start over whenever the HUD closes,
// otherwise the first reading of the next game would average the whole time since the last one.
static unsigned long long beforeIdle, beforeTotal;

static std::wstring trim(std::wstring s)
{
    auto first = s.find_first_not_of(L" \t\r\n");
    return first == s.npos ? L"" : s.substr(first, s.find_last_not_of(L" \t\r\n") - first + 1);
}
static std::wstring lower(std::wstring s)
{
    for (auto &c : s)
        c = static_cast<wchar_t>(towlower(c));
    return s;
}
static void loadConfig(bool force = false)
{
    auto path = root / L"game-mode.txt";
    WIN32_FILE_ATTRIBUTE_DATA a{};
    if (!GetFileAttributesExW(path.c_str(), GetFileExInfoStandard, &a))
        return;
    if (!force && CompareFileTime(&a.ftLastWriteTime, &configTime) == 0)
        return;
    configTime = a.ftLastWriteTime;
    std::wifstream in(path);
    if (!in)
        return;
    games.clear();
    quiet = {L"chrome.exe",
             L"msedge.exe",
             L"firefox.exe",
             L"brave.exe",
             L"opera.exe",
             L"vivaldi.exe",
             L"vlc.exe",
             L"mpv.exe",
             L"potplayermini64.exe",
             L"wmplayer.exe",
             L"spotify.exe",
             L"powerpnt.exe",
             L"acrord32.exe",
             L"acrobat.exe",
             L"zen.exe",
             L"discord.exe",
             L"slack.exe",
             L"obsidian.exe",
             L"cursor.exe",
             L"windowsterminal.exe",
             L"zoom.exe",
             L"teams.exe",
             L"ms-teams.exe",
             L"code.exe",
             L"claude.exe",
             L"mstsc.exe"};
    forced = false;
    hudEnabled = true;
    useRtss = true;
    hiddenMetrics.clear();
    cardStyle = false;
    ringStyle = false;
    memoryCard = true;
    desktopEnabled = true;
    grid = false;
    thermals = true;
    position = L"top-right";
    std::wstring line;
    while (std::getline(in, line))
    {
        auto comment = line.find(L'#');
        if (comment != line.npos)
            line.resize(comment);
        auto sep = line.find(L':');
        if (sep == line.npos)
            continue;
        auto key = lower(trim(line.substr(0, sep))), value = lower(trim(line.substr(sep + 1)));
        if (key == L"game")
            games.insert(value);
        else if (key == L"quiet")
            quiet.insert(value);
        else if (key == L"force")
            forced = value == L"on";
        else if (key == L"hud")
            hudEnabled = value != L"off";
        else if (key == L"rtss")
            useRtss = value != L"off";
        else if (key == L"hud-style")
        {
            cardStyle = value == L"card";
            ringStyle = value == L"rings";
        }
        else if (key == L"hidden-metrics")
            hiddenMetrics = L"," + value + L",";
        else if (key == L"temperatures")
            thermals = value != L"off";
        else if (key == L"desktop")
            desktopEnabled = value != L"off";
        else if (key == L"hud-layout")
            grid = value == L"grid";
        else if (key == L"memory-card")
            memoryCard = value != L"off";
        else if (key == L"hud-position")
            position = value;
    }
    memoryCard = memoryCard && visibleMetric(L"ram");
}
static std::wstring processName(DWORD pid)
{
    static DWORD lastPid;
    static std::wstring name;
    if (lastPid == pid)
        return name;
    lastPid = pid;
    name.clear();
    HANDLE p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (p)
    {
        wchar_t buf[1024];
        DWORD len = 1024;
        if (QueryFullProcessImageNameW(p, 0, buf, &len))
            name = lower(fs::path(buf).filename().wstring());
        CloseHandle(p);
    }
    return name;
}
// A shell flyout can temporarily take focus over a game.
static int classify(bool &display, HMONITOR &monitor)
{
    HWND fg = GetForegroundWindow();
    if (forced)
    {
        monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY);
        display = hudEnabled;
        DWORD front = 0;
        if (fg && GetWindowThreadProcessId(fg, &front) && front != GetCurrentProcessId())
            lastGamePid = front; // lets a forced run be tried against any app that is presenting frames
        return 1;
    }
    if (!fg)
        return -1;
    DWORD pid = 0;
    GetWindowThreadProcessId(fg, &pid);
    if (pid == GetCurrentProcessId())
        return -1;
    auto name = processName(pid);
    if (name == L"hilt.exe" || name.find(L"hiltdesktop") == 0)
        return 0;
    if (name == L"explorer.exe")
    {
        wchar_t cls[100] = {};
        GetClassNameW(fg, cls, 100);
        return wcscmp(cls, L"Progman") == 0 || wcscmp(cls, L"WorkerW") == 0 ||
                       wcscmp(cls, L"CabinetWClass") == 0
                   ? 0
                   : -1;
    }
    static const std::set<std::wstring> transient = {L"searchhost.exe",
                                                     L"startmenuexperiencehost.exe",
                                                     L"shellexperiencehost.exe",
                                                     L"textinputhost.exe",
                                                     L"gamebar.exe",
                                                     L"gamebarftserver.exe",
                                                     L"glazewm.exe",
                                                     L"taskmgr.exe"};
    if (transient.count(name))
        return -1;
    monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
    MONITORINFO m{sizeof(m)};
    RECT r{};
    if (!GetMonitorInfoW(monitor, &m) || !GetWindowRect(fg, &r))
        return 0;
    bool listed = games.count(name) > 0;
    LONG_PTR style = GetWindowLongPtrW(fg, GWL_STYLE);
    bool borderless = (style & WS_CAPTION) != WS_CAPTION && !(style & WS_THICKFRAME);
    bool covers = r.left <= m.rcMonitor.left && r.top <= m.rcMonitor.top && r.right >= m.rcMonitor.right &&
                  r.bottom >= m.rcMonitor.bottom;
    // Close to the whole monitor. The old tolerance (32 px top, 70 px bottom) also matched any
    // maximised frameless app (Figma, Notion, Postman...) that merely leaves room for the taskbar,
    // which hid the desktop bar and showed the HUD over ordinary work.
    bool nearlyFull = !quiet.count(name) && r.left <= m.rcMonitor.left + 8 && r.top <= m.rcMonitor.top + 8 &&
                      r.right >= m.rcMonitor.right - 8 && r.bottom >= m.rcMonitor.bottom - 8;
    QUERY_USER_NOTIFICATION_STATE state{};
    bool exclusive = SUCCEEDED(SHQueryUserNotificationState(&state)) && state == QUNS_RUNNING_D3D_FULL_SCREEN;
    display = hudEnabled && (listed || !quiet.count(name));
    bool game = listed || exclusive || (borderless && (covers || nearlyFull));
    if (game)
        lastGamePid = pid;
    return game ? 1 : 0;
}
static unsigned long long ticks(FILETIME t)
{
    return (static_cast<unsigned long long>(t.dwHighDateTime) << 32) | t.dwLowDateTime;
}
struct Gpu
{
    struct Util
    {
        unsigned gpu, memory;
    };
    struct Memory
    {
        unsigned long long total, free, used;
    };
    HMODULE lib{};
    void *device{};
    bool tried{}, initialized{};
    using Init = int (*)();
    using Device = int (*)(unsigned, void **);
    using Usage = int (*)(void *, Util *);
    using Temp = int (*)(void *, unsigned, unsigned *);
    using Mem = int (*)(void *, Memory *);
    Usage usage{};
    Temp temp{};
    Mem mem{};
    Init shutdown{};
    void open()
    {
        if (tried)
            return;
        tried = true;
        lib = LoadLibraryExW(L"nvml.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!lib)
            return;
        auto init = reinterpret_cast<Init>(GetProcAddress(lib, "nvmlInit_v2"));
        auto get = reinterpret_cast<Device>(GetProcAddress(lib, "nvmlDeviceGetHandleByIndex_v2"));
        shutdown = reinterpret_cast<Init>(GetProcAddress(lib, "nvmlShutdown"));
        usage = reinterpret_cast<Usage>(GetProcAddress(lib, "nvmlDeviceGetUtilizationRates"));
        temp = reinterpret_cast<Temp>(GetProcAddress(lib, "nvmlDeviceGetTemperature"));
        mem = reinterpret_cast<Mem>(GetProcAddress(lib, "nvmlDeviceGetMemoryInfo"));
        if (init && get && (initialized = (init() == 0)))
            get(0, &device);
    }
    void close()
    {
        if (initialized && shutdown)
            shutdown();
        if (lib)
            FreeLibrary(lib);
        *this = Gpu{};
    }
} gpu;
static PDH_HQUERY thermalQuery;
static PDH_HCOUNTER thermalCounter;
static bool thermalProbed;
// Hottest ACPI thermal zone in degrees Celsius, or 0 when Windows does not report one.
static int temperature()
{
    if (!thermalProbed)
    {
        thermalProbed = true;
        if (PdhOpenQueryW(nullptr, 0, &thermalQuery) == ERROR_SUCCESS)
            PdhAddEnglishCounterW(thermalQuery, L"\\Thermal Zone Information(*)\\Temperature", 0,
                                  &thermalCounter);
    }
    if (!thermalCounter || PdhCollectQueryData(thermalQuery) != ERROR_SUCCESS)
        return 0;
    DWORD size = 0, count = 0;
    if (PdhGetFormattedCounterArrayW(thermalCounter, PDH_FMT_DOUBLE, &size, &count, nullptr) != PDH_MORE_DATA ||
        size > 65536)
        return 0;
    std::vector<unsigned char> buf(size);
    auto data = reinterpret_cast<PDH_FMT_COUNTERVALUE_ITEM_W *>(buf.data());
    if (PdhGetFormattedCounterArrayW(thermalCounter, PDH_FMT_DOUBLE, &size, &count, data) != ERROR_SUCCESS)
        return 0;
    int hottest = 0;
    for (DWORD i = 0; i < count; i++)
    {
        // The counter is in kelvin.
        int c = static_cast<int>(data[i].FmtValue.doubleValue - 273.15);
        if (data[i].FmtValue.CStatus <= 1 && c < 130)
            hottest = std::max(c, hottest);
    }
    return hottest;
}
// ---- FPS and frametime ----------------------------------------------------------------------------
// The game's own frame pacing, read the way PresentMon does it: an Event Tracing for Windows session on
// the Microsoft-Windows-DXGI provider, whose Present_Start event (id 42) fires once per presented frame.
// The session needs administrator rights (or Performance Log Users). It only runs while a game is in
// front and the FPS tile is on, so it costs nothing otherwise.
namespace fpsmon
{
static const GUID dxgi = {0xCA11C036, 0x0102, 0x4A2D, {0xA6, 0xAD, 0xF0, 0x3C, 0xFE, 0xD5, 0xD3, 0xC9}};
static wchar_t sessionName[] = L"HiltFpsSession";
static std::atomic<DWORD> targetPid{0};
static std::atomic<bool> running{false}, failed{false};
static std::atomic<TRACEHANDLE> session{0};
static std::mutex lock;
static std::deque<double> times; // Present_Start timestamps in ms (QPC), last ~10 s, one game process
static std::thread worker;
static double qpcMs;
static constexpr size_t props = sizeof(EVENT_TRACE_PROPERTIES) + 2 * 128;

static void fill(std::vector<char> &b)
{
    b.assign(props, 0);
    auto *p = reinterpret_cast<EVENT_TRACE_PROPERTIES *>(b.data());
    p->Wnode.BufferSize = static_cast<ULONG>(props);
    p->Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p->Wnode.ClientContext = 1; // timestamps in QueryPerformanceCounter ticks
    p->LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    p->LoggerNameOffset = sizeof(EVENT_TRACE_PROPERTIES);
    p->BufferSize = 64;
    p->MinimumBuffers = 4;
    p->MaximumBuffers = 16;
    p->FlushTimer = 1;
}
static void WINAPI onEvent(PEVENT_RECORD r)
{
    if (r->EventHeader.EventDescriptor.Id != 42 || !IsEqualGUID(r->EventHeader.ProviderId, dxgi))
        return;
    if (r->EventHeader.ProcessId != targetPid.load())
        return;
    double ms = static_cast<double>(r->EventHeader.TimeStamp.QuadPart) * qpcMs;
    std::lock_guard<std::mutex> g(lock);
    if (!times.empty() && ms < times.back()) // out of order: start over
        times.clear();
    times.push_back(ms);
    while (!times.empty() && ms - times.front() > 10000.0)
        times.pop_front();
}
static void run()
{
    std::vector<char> b;
    fill(b);
    TRACEHANDLE h = 0;
    ULONG st = StartTraceW(&h, sessionName, reinterpret_cast<EVENT_TRACE_PROPERTIES *>(b.data()));
    if (st == ERROR_ALREADY_EXISTS) // left behind by a crash: stop it and start again
    {
        std::vector<char> o;
        fill(o);
        ControlTraceW(0, sessionName, reinterpret_cast<EVENT_TRACE_PROPERTIES *>(o.data()), EVENT_TRACE_CONTROL_STOP);
        fill(b);
        st = StartTraceW(&h, sessionName, reinterpret_cast<EVENT_TRACE_PROPERTIES *>(b.data()));
    }
    if (st != ERROR_SUCCESS)
    {
        failed = true;
        running = false;
        return;
    }
    session = h;
    if (EnableTraceEx2(h, &dxgi, EVENT_CONTROL_CODE_ENABLE_PROVIDER, TRACE_LEVEL_INFORMATION, 0x8000000000000002ULL, 0,
                       0, nullptr) != ERROR_SUCCESS)
        failed = true;
    EVENT_TRACE_LOGFILEW lf{};
    lf.LoggerName = sessionName;
    lf.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
    lf.EventRecordCallback = onEvent;
    TRACEHANDLE c = OpenTraceW(&lf);
    if (c != INVALID_PROCESSTRACE_HANDLE)
    {
        ProcessTrace(&c, 1, nullptr, nullptr); // returns when the session is stopped
        CloseTrace(c);
    }
    else
        failed = true;
}
static void start()
{
    if (running.exchange(true))
        return;
    if (worker.joinable()) // a previous attempt that failed to start has already finished
        worker.join();
    failed = false;
    LARGE_INTEGER f;
    QueryPerformanceFrequency(&f);
    qpcMs = 1000.0 / static_cast<double>(f.QuadPart);
    worker = std::thread(run);
}
static void stop()
{
    if (!running.exchange(false) && !worker.joinable())
        return;
    if (TRACEHANDLE h = session.exchange(0))
    {
        std::vector<char> b;
        fill(b);
        EnableTraceEx2(h, &dxgi, EVENT_CONTROL_CODE_DISABLE_PROVIDER, 0, 0, 0, 0, nullptr);
        ControlTraceW(h, nullptr, reinterpret_cast<EVENT_TRACE_PROPERTIES *>(b.data()), EVENT_TRACE_CONTROL_STOP);
    }
    if (worker.joinable())
        worker.join();
    std::lock_guard<std::mutex> g(lock);
    times.clear();
}
static void follow(DWORD pid)
{
    if (targetPid.exchange(pid) != pid)
    {
        std::lock_guard<std::mutex> g(lock);
        times.clear();
    }
}
struct Reading
{
    bool ok = false;
    int fps = 0;
    double avg = 0, low = 0; // ms
};
static Reading read()
{
    Reading r;
    LARGE_INTEGER n;
    QueryPerformanceCounter(&n);
    double now = static_cast<double>(n.QuadPart) * qpcMs;
    std::lock_guard<std::mutex> g(lock);
    if (times.size() < 3 || now - times.back() > 2000.0) // nothing presented lately: game paused or minimised
        return r;
    std::vector<double> frames;
    int inLastSecond = 0;
    for (size_t i = 1; i < times.size(); ++i)
        frames.push_back(times[i] - times[i - 1]);
    for (double t : times)
        if (times.back() - t <= 1000.0)
            ++inLastSecond;
    double sum = 0;
    for (double f : frames)
        sum += f;
    std::vector<double> worst = frames;
    std::sort(worst.begin(), worst.end(), std::greater<double>());
    size_t cut = std::max<size_t>(1, worst.size() / 100);
    double low = 0;
    for (size_t i = 0; i < cut; ++i)
        low += worst[i];
    r.ok = true;
    r.avg = sum / frames.size();
    r.low = low / cut;
    // frames per second over the last second; before a full second has passed use the average
    r.fps = static_cast<int>((times.back() - times.front() >= 1000.0 ? inLastSecond - 1 : 1000.0 / r.avg) + .5);
    return r;
}
} // namespace fpsmon
static Item fpsItem()
{
    Item it{L"FPS", L"--", L"", -1};
    it.fps = true;
    auto r = fpsmon::read();
    if (r.ok)
    {
        wchar_t b[32];
        it.value = std::to_wstring(r.fps);
        swprintf_s(b, L"%.1fms", r.avg);
        it.sub = b;
        swprintf_s(b, L"1%% low %d", static_cast<int>(1000.0 / r.low + .5));
        it.extra = b;
    }
    else if (fpsmon::failed)
        it.extra = L"needs admin";
    return it;
}
static std::wstring percentText(int v) { return v < 0 ? L"—" : std::to_wstring(v) + L"%"; }
static std::wstring degrees(int c) { return c > 0 ? std::to_wstring(c) + L"°" : L""; }
static void sample()
{
    items.clear();
    if (visibleMetric(L"fps"))
        items.push_back(fpsItem());
    FILETIME idle{}, kernel{}, user{};
    GetSystemTimes(&idle, &kernel, &user);
    auto total = ticks(kernel) + ticks(user);
    auto delta = total - beforeTotal;
    int cpu = -1;
    if (beforeTotal && delta)
        cpu = std::clamp(static_cast<int>(100 - (ticks(idle) - beforeIdle) * 100 / delta), 0, 100);
    beforeIdle = ticks(idle);
    beforeTotal = total;
    if (visibleMetric(L"cpu"))
        items.push_back({L"CPU", percentText(cpu), thermals ? degrees(temperature()) : L"", cpu});
    gpu.open();
    Gpu::Util u{};
    unsigned t = 0;
    Gpu::Memory mem{};
    bool haveGpu = gpu.device && gpu.usage && gpu.usage(gpu.device, &u) == 0;
    bool haveTemp = thermals && gpu.device && gpu.temp && gpu.temp(gpu.device, 0, &t) == 0;
    if (visibleMetric(L"gpu"))
        items.push_back({L"GPU", percentText(haveGpu ? static_cast<int>(u.gpu) : -1),
                         haveTemp ? degrees(static_cast<int>(t)) : L"", haveGpu ? static_cast<int>(u.gpu) : -1});
    if (visibleMetric(L"vram") && gpu.device && gpu.mem && gpu.mem(gpu.device, &mem) == 0 && mem.total)
    {
        wchar_t b[32];
        swprintf_s(b, L"%.1fG", mem.used / 1073741824.);
        int used = static_cast<int>(mem.used * 100 / mem.total);
        items.push_back({L"VRAM", percentText(used), b, used});
    }
    MEMORYSTATUSEX m{sizeof(m)};
    memoryPercent = -1;
    memoryValue = L"Unavailable";
    if (visibleMetric(L"ram") && GlobalMemoryStatusEx(&m))
    {
        memoryPercent = static_cast<int>(m.dwMemoryLoad);
        wchar_t amount[64];
        swprintf_s(amount, L"%.1f / %.1f GiB", (m.ullTotalPhys - m.ullAvailPhys) / 1073741824., m.ullTotalPhys / 1073741824.);
        memoryValue = amount;
        items.push_back({L"RAM", percentText(memoryPercent), L"", memoryPercent});
    }
    SYSTEM_POWER_STATUS p{};
    if (visibleMetric(L"battery") && GetSystemPowerStatus(&p) && p.ACLineStatus != 1 && p.BatteryLifePercent <= 100)
        items.push_back({L"BAT", percentText(p.BatteryLifePercent), L"", p.BatteryLifePercent});
    if (visibleMetric(L"clock"))
    {
        wchar_t time[32] = {}, mark[16] = {};
        GetTimeFormatW(LOCALE_USER_DEFAULT, 0, nullptr, L"h:mm", time, 32);
        GetTimeFormatW(LOCALE_USER_DEFAULT, 0, nullptr, L"tt", mark, 16);
        Item clock{L"TIME", time, mark, -1};
        clock.clock = true;
        items.push_back(clock);
    }
}
// ---- RivaTuner (RTSS) bridge ----------------------------------------------------------------------
// Fullscreen-exclusive games hand the whole display to the game, so no ordinary window can draw over
// them. RTSS (the engine behind MSI Afterburner's overlay) hooks the game itself, and it lets other
// programs put text into a shared slot. When RTSS has hooked the game that is in front, the stats go
// there instead of into our own window.
static const char *rtssName = "Hilt";
static bool rtssActive;
static BYTE *rtssOpen(HANDLE &map)
{
    map = OpenFileMappingA(FILE_MAP_ALL_ACCESS, FALSE, "RTSSSharedMemoryV2");
    if (!map)
        return nullptr;
    BYTE *p = static_cast<BYTE *>(MapViewOfFile(map, FILE_MAP_ALL_ACCESS, 0, 0, 0));
    if (p && (*reinterpret_cast<DWORD *>(p) != 'RTSS' || *reinterpret_cast<DWORD *>(p + 4) < 0x00020000))
    {
        UnmapViewOfFile(p);
        p = nullptr;
    }
    if (!p)
    {
        CloseHandle(map);
        map = nullptr;
    }
    return p;
}
static bool rtssHooked(BYTE *p, DWORD pid)
{
    DWORD entry = *reinterpret_cast<DWORD *>(p + 8), offset = *reinterpret_cast<DWORD *>(p + 12),
          count = *reinterpret_cast<DWORD *>(p + 16);
    for (DWORD i = 0; i < count && entry; i++)
        if (*reinterpret_cast<DWORD *>(p + offset + i * entry) == pid)
            return true;
    return false;
}
// RTSS multiplies picture sizes by the game's OSD zoom ("pixel" ratio in its app entry, offset 324).
static DWORD rtssPixel = 1;
static void rtssReadZoom(BYTE *p, DWORD pid)
{
    DWORD entry = *reinterpret_cast<DWORD *>(p + 8), offset = *reinterpret_cast<DWORD *>(p + 12),
          count = *reinterpret_cast<DWORD *>(p + 16);
    rtssPixel = 1;
    if (entry < 328)
        return;
    for (DWORD i = 0; i < count; i++)
    {
        BYTE *e = p + offset + i * entry;
        if (*reinterpret_cast<DWORD *>(e) == pid)
        {
            DWORD z = *reinterpret_cast<DWORD *>(e + 324);
            rtssPixel = z >= 1 && z <= 8 ? z : 1;
            return;
        }
    }
}
static std::string rtssText()
{
    // RTSS colour aliases: C0 muted label, C1 value, C2 normal, C3 warm, C4 hot, C5 Hilt accent.
    // <B=w,h,Rn> draws a rounded bar, so each metric gets a level bar sized by its percentage.
    std::wstring w = L"<C0=8A93A0><C1=F2F4F7><C2=5DD39E><C3=F2B84B><C4=F2545B><C5=FF2483>";
    w += L"<C5>HILT";
    auto pad = [](std::wstring s, size_t n) {
        while (s.size() < n)
            s += L' ';
        return s;
    };
    for (const auto &it : items)
    {
        w += L"\n";
        const wchar_t *tone = it.percent < 0 ? L"<C1>" : it.percent >= 90 ? L"<C4>" : it.percent >= 70 ? L"<C3>" : L"<C2>";
        // Fixed column widths keep the bars lined up from row to row.
        w += L"<C0>" + pad(it.label, 5) + tone + pad(it.value, 5);
        if (!it.sub.empty() || it.percent >= 0)
            w += L"<C1>" + pad(it.sub, 5);
        if (it.percent >= 0)
        {
            int width = std::max(2, it.percent * 6 / 10);
            w += std::wstring(tone) + L"<B=" + std::to_wstring(width) + L",5,R2>";
        }
    }
    for (auto &c : w)
        if (c == L'—')
            c = L'-';
    int n = WideCharToMultiByte(CP_ACP, 0, w.c_str(), -1, nullptr, 0, nullptr, nullptr);
    std::string out(n > 0 ? n - 1 : 0, '\0');
    if (n > 1)
        WideCharToMultiByte(CP_ACP, 0, w.c_str(), -1, &out[0], n, nullptr, nullptr);
    return out;
}
// Writes (or clears, when text is null) our slot. Returns true when the slot was ours to write.
static bool rtssWrite(BYTE *p, const char *text)
{
    DWORD entrySize = *reinterpret_cast<DWORD *>(p + 20), offset = *reinterpret_cast<DWORD *>(p + 24),
          count = *reinterpret_cast<DWORD *>(p + 28), version = *reinterpret_cast<DWORD *>(p + 4);
    for (int pass = 0; pass < 2; pass++)
        for (DWORD i = 1; i < count; i++) // slot 0 belongs to Afterburner
        {
            BYTE *e = p + offset + i * entrySize;
            char *ownerField = reinterpret_cast<char *>(e + 256);
            if (pass && !strlen(ownerField) && text)
                strcpy_s(ownerField, 256, rtssName);
            if (strcmp(ownerField, rtssName) != 0)
                continue;
            char *slot = reinterpret_cast<char *>(e + (version >= 0x00020007 ? 512 : 0));
            size_t cap = version >= 0x00020007 ? 4096 : 256;
            bool lock = version >= 0x0002000e;
            if (lock && _interlockedbittestandset(reinterpret_cast<volatile LONG *>(p + 36), 0))
                return true; // the renderer is reading right now; the next refresh will land
            if (text)
                strncpy_s(slot, cap, text, cap - 1);
            else
            {
                slot[0] = 0;
                ownerField[0] = 0;
            }
            if (lock)
                *reinterpret_cast<volatile LONG *>(p + 36) = 0;
            ++*reinterpret_cast<DWORD *>(p + 32);
            return true;
        }
    return false;
}
static void rtssRelease()
{
    if (!rtssActive)
        return;
    rtssActive = false;
    HANDLE map = nullptr;
    if (BYTE *p = rtssOpen(map))
    {
        rtssWrite(p, nullptr);
        UnmapViewOfFile(p);
        CloseHandle(map);
    }
}
static void releaseHud();
static bool rtssImage(std::string &text);
// RTSS draws at its own corner (top-left unless the user changed it in RTSS), so the "HUD position"
// setting has to be sent to it as an explicit <P=x,y> in the game's own pixels.
static int rtssBoxW, rtssBoxH;
static bool gameClientSize(DWORD pid, int &w, int &h)
{
    struct Find
    {
        DWORD pid;
        long area;
        int w, h;
    } f{pid, 0, 0, 0};
    // The window the player is looking at wins; otherwise the biggest visible one.
    HWND fg = GetForegroundWindow();
    DWORD fgPid = 0;
    RECT fr{};
    if (fg)
        GetWindowThreadProcessId(fg, &fgPid);
    if (fg && fgPid == pid && IsWindowVisible(fg) && GetClientRect(fg, &fr) && fr.right > 0 && fr.bottom > 0)
    {
        w = fr.right;
        h = fr.bottom;
        return true;
    }
    EnumWindows(
        [](HWND hw, LPARAM lp) -> BOOL {
            auto *f = reinterpret_cast<Find *>(lp);
            DWORD p = 0;
            GetWindowThreadProcessId(hw, &p);
            RECT r{};
            if (p == f->pid && IsWindowVisible(hw) && GetClientRect(hw, &r) && r.right * r.bottom > f->area)
                f->area = r.right * r.bottom, f->w = r.right, f->h = r.bottom;
            return TRUE;
        },
        reinterpret_cast<LPARAM>(&f));
    w = f.w;
    h = f.h;
    return f.area > 0;
}
static std::string rtssPlacement()
{
    int W = 0, H = 0;
    if (rtssBoxW <= 0 || !gameClientSize(lastGamePid, W, H))
        return "";
    const int margin = 14; // the picture already carries this much room at its top and left
    int x = 0, y = 0;
    if (position.find(L"left") == std::wstring::npos)
        x = position.find(L"center") != std::wstring::npos ? (W - rtssBoxW) / 2 : W - rtssBoxW - margin;
    if (position.find(L"bottom") == 0)
        y = H - rtssBoxH - margin;
    int z = static_cast<int>(std::max<DWORD>(rtssPixel, 1));
    std::string tag = "<P=" + std::to_string(std::max(x, 0) / z) + "," + std::to_string(std::max(y, 0) / z) + ">";
    return tag;
}
// True when RTSS drew (or will draw) the stats, so our own window is not needed.
static bool rtssPublish()
{
    if (!useRtss || !gaming || !lastGamePid)
        return false;
    HANDLE map = nullptr;
    BYTE *p = rtssOpen(map);
    if (!p)
        return false;
    bool ok = false;
    if (rtssHooked(p, lastGamePid))
    {
        sample();
        rtssReadZoom(p, lastGamePid);
        std::string text;
        if (rtssImage(text)) // the real pill/card as an image
            text = rtssPlacement() + text;
        else // plain coloured text if that fails
            text = rtssText();
        ok = rtssWrite(p, text.c_str());
        rtssActive = rtssActive || ok;
    }
    UnmapViewOfFile(p);
    CloseHandle(map);
    return ok;
}
static void releaseHud()
{
    rtssRelease();
    if (hud)
    {
        DestroyWindow(hud);
        hud = nullptr;
    }
    lastSignature.clear();
    beforeIdle = beforeTotal = 0;
    gpu.close();
    if (thermalQuery)
        PdhCloseQuery(thermalQuery);
    thermalQuery = nullptr;
    thermalCounter = nullptr;
    thermalProbed = false;
}
static LRESULT CALLBACK hudProc(HWND w, UINT msg, WPARAM wp, LPARAM lp)
{
    if (msg == WM_NCHITTEST)
        return HTTRANSPARENT;
    if (msg == WM_MOUSEACTIVATE)
        return MA_NOACTIVATE;
    if (msg == WM_PAINT)
    {
        // The window is drawn with UpdateLayeredWindow; there is nothing to paint here.
        PAINTSTRUCT paint;
        BeginPaint(w, &paint);
        EndPaint(w, &paint);
        return 0;
    }
    return DefWindowProcW(w, msg, wp, lp);
}

// ---------------------------------------------------------------- drawing (GDI+, per-pixel alpha)
struct Palette
{
    Color surface, edge, ink, muted, track, tile, accent, warn, crit;
    bool plain; // high-contrast mode: system colours only
};
static Palette palette(bool accessible)
{
    auto sys = [](int index) {
        COLORREF c = GetSysColor(index);
        return Color(255, GetRValue(c), GetGValue(c), GetBValue(c));
    };
    if (accessible)
    {
        Color window = sys(COLOR_WINDOW), text = sys(COLOR_WINDOWTEXT);
        return {window, text, text, text, text, window, text, text, text, true};
    }
    return {Color(246, 11, 11, 12),   Color(255, 40, 40, 43),   Color(255, 242, 242, 238),
            Color(255, 140, 140, 136), Color(255, 46, 46, 50),    Color(255, 22, 22, 24),
            Color(255, 255, 77, 46),   Color(255, 245, 197, 24),  Color(255, 255, 77, 46), false};
}
static Color level(int percent, const Palette &p)
{
    return percent >= 90 ? p.crit : percent >= 75 ? p.warn : p.ink;
}
static void roundedRect(GraphicsPath &path, RectF r, float radius)
{
    float d = std::min(radius * 2, std::min(r.Width, r.Height));
    path.AddArc(r.X, r.Y, d, d, 180, 90);
    path.AddArc(r.X + r.Width - d, r.Y, d, d, 270, 90);
    path.AddArc(r.X + r.Width - d, r.Y + r.Height - d, d, d, 0, 90);
    path.AddArc(r.X, r.Y + r.Height - d, d, d, 90, 90);
    path.CloseFigure();
}
static void fillRounded(Graphics &g, RectF r, float radius, Color fill, Color edge, float edgeWidth)
{
    GraphicsPath path;
    roundedRect(path, r, radius);
    SolidBrush brush(fill);
    g.FillPath(&brush, &path);
    if (edgeWidth > 0)
    {
        Pen pen(edge, edgeWidth);
        g.DrawPath(&pen, &path);
    }
}
static std::unique_ptr<Font> font(float px, bool bold)
{
    int style = bold && mono->IsStyleAvailable(FontStyleBold) ? FontStyleBold : FontStyleRegular;
    return std::make_unique<Font>(mono, px, style, UnitPixel);
}
static void write(Graphics &g, const std::wstring &s, const Font &f, RectF box, Color color, StringAlignment across,
                  StringAlignment down = StringAlignmentCenter)
{
    StringFormat format(StringFormatFlagsNoWrap | StringFormatFlagsNoClip);
    format.SetAlignment(across);
    format.SetLineAlignment(down);
    format.SetTrimming(StringTrimmingEllipsisCharacter);
    SolidBrush brush(color);
    g.DrawString(s.c_str(), -1, &f, box, &format, &brush);
}
static void ring(Graphics &g, RectF box, float stroke, int percent, const Palette &p)
{
    box.X += stroke / 2;
    box.Y += stroke / 2;
    box.Width -= stroke;
    box.Height -= stroke;
    Pen track(p.track, stroke);
    g.DrawEllipse(&track, box);
    if (percent > 0)
    {
        Pen arc(level(percent, p), stroke);
        arc.SetStartCap(LineCapRound);
        arc.SetEndCap(LineCapRound);
        g.DrawArc(&arc, box, -90.f, 3.6f * std::min(percent, 100));
    }
}
// A row of dots that fills from the left, like the dot-matrix gauges in the reference.
static void dots(Graphics &g, float x, float y, float width, int count, int percent, float radius, const Palette &p)
{
    int filled = percent < 0 ? 0 : static_cast<int>(count * std::min(percent, 100) / 100.f + .5f);
    SolidBrush on(level(percent, p)), off(p.track);
    float step = width / count;
    for (int i = 0; i < count; ++i)
        g.FillEllipse(i < filled ? &on : &off, x + step * (i + .5f) - radius, y - radius, radius * 2, radius * 2);
}

struct Frame
{
    int w = 0, h = 0;
};
static std::vector<const Item *> tiles()
{
    std::vector<const Item *> list;
    for (const auto &item : items)
        if (!(cardStyle && memoryCard && item.label == L"RAM"))
            list.push_back(&item);
    return list;
}
// ---- the one-line pill: the original Zebar stats pill, "CPU  12% 55°C · GPU ... · RAM  45% · 12:59 PM" ----
struct Run
{
    std::wstring text;
    Color color;
};
static constexpr float zebarPx = 13.5f; // the old pill used 11.5; this one is easier to read in a game
static float zebarChar(float s)
{
    static float cached = 0, cachedScale = 0;
    if (cached > 0 && cachedScale == s)
        return cached;
    Bitmap probe(1, 1, PixelFormat32bppARGB);
    Graphics g(&probe);
    Font f(mono, zebarPx * s, FontStyleRegular, UnitPixel);
    RectF box;
    g.MeasureString(L"0000000000", -1, &f, PointF(0, 0), StringFormat::GenericTypographic(), &box);
    cachedScale = s;
    return cached = box.Width / 10.f;
}
static std::wstring padLeft(std::wstring v, size_t n)
{
    while (v.size() < n)
        v = L" " + v;
    return v;
}
// Fixed-width fields keep the pill from jittering as numbers change.
static std::vector<Run> zebarRuns(const Palette &p)
{
    Color dim = p.plain ? p.muted : Color(255, 146, 148, 166), txt = p.plain ? p.ink : Color(255, 238, 238, 246),
          good = p.plain ? p.ink : Color(255, 124, 224, 168), warn = p.plain ? p.ink : Color(255, 242, 196, 109),
          bad = p.plain ? p.ink : Color(255, 255, 107, 107);
    std::vector<Run> runs;
    for (const Item *it : tiles())
    {
        if (!runs.empty())
            runs.push_back({L" · ", dim});
        if (it->clock)
        {
            runs.push_back({padLeft(it->value, 5) + L" " + it->sub, txt});
            continue;
        }
        runs.push_back({it->label + L" ", dim});
        runs.push_back({padLeft(it->value, 4), it->label == L"BAT" && it->percent <= 20 ? bad : txt});
        if (it->sub.empty())
            continue;
        runs.push_back({L" ", dim});
        if (it->sub.back() == L'°')
        {
            int t = _wtoi(it->sub.c_str());
            runs.push_back({padLeft(it->sub + L"C", 4), t >= 85 ? bad : t >= 75 ? warn : good});
        }
        else
            runs.push_back({padLeft(it->sub, it->fps ? 6 : 5), txt});
    }
    return runs;
}
static Frame zebarFrame(float s)
{
    size_t chars = 0;
    for (const auto &r : zebarRuns(palette(false)))
        chars += r.text.size();
    if (!chars)
        return {};
    return {static_cast<int>(chars * zebarChar(s) + 2 * 16 * s), static_cast<int>(34 * s)};
}
static Frame measure(float s)
{
    auto list = tiles();
    int count = static_cast<int>(list.size());
    if (!cardStyle && !ringStyle)
        return zebarFrame(s);
    if (!cardStyle)
        return count ? Frame{static_cast<int>(2 * 12 * s + count * 70 * s), static_cast<int>(70 * s)} : Frame{};
    if (!count && !memoryCard)
        return {};
    int cols = std::max(grid ? 2 : std::max(count, 1), memoryCard ? 2 : 1);
    if (grid && count == 1 && !memoryCard)
        cols = 1;
    int rows = (count + (grid ? 2 : std::max(count, 1)) - 1) / (grid ? 2 : std::max(count, 1));
    float w = 2 * 8 + cols * 98 + (cols - 1) * 6;
    float h = 2 * 8 + (memoryCard ? 44 + (rows ? 6 : 0) : 0) + rows * 54 + (rows > 1 ? (rows - 1) * 6 : 0);
    return {static_cast<int>(w * s), static_cast<int>(h * s)};
}
// The one-line pill: translucent dark bar, dim labels, bright values, temperatures coloured by heat.
static void drawZebar(Graphics &g, Frame f, float s, const Palette &p)
{
    float w = static_cast<float>(f.w), h = static_cast<float>(f.h);
    Color surface = p.plain ? p.surface : Color(214, 14, 14, 20), edge = p.plain ? p.edge : Color(46, 255, 255, 255);
    fillRounded(g, RectF(.5f, .5f, w - 1, h - 1), h / 2, surface, edge, std::max(1.f, s));
    auto text = font(zebarPx * s, false);
    float cw = zebarChar(s), x = 16 * s, y = (h - text->GetHeight(&g)) / 2;
    SolidBrush brush(Color(255, 255, 255, 255));
    for (const auto &r : zebarRuns(p))
    {
        brush.SetColor(r.color);
        g.DrawString(r.text.c_str(), -1, text.get(), PointF(x, y), StringFormat::GenericTypographic(), &brush);
        x += r.text.size() * cw;
    }
}
// The pill with a ring gauge per metric (optional style "rings").
static void drawRings(Graphics &g, Frame f, float s, const Palette &p)
{
    auto list = tiles();
    float h = static_cast<float>(f.h), w = static_cast<float>(f.w);
    fillRounded(g, RectF(.5f, .5f, w - 1, h - 1), h / 2, p.surface, p.edge, std::max(1.f, s));
    auto value = font(12 * s, true), big = font(16 * s, true), label = font(10.5f * s, false);
    for (size_t i = 0; i < list.size(); ++i)
    {
        const Item &item = *list[i];
        float cx = 12 * s + (i + .5f) * 70 * s;
        RectF slot(cx - 17 * s, 9 * s, 34 * s, 34 * s);
        if (item.clock)
        {
            write(g, item.value, *big, RectF(cx - 35 * s, 9 * s, 70 * s, 34 * s), p.ink, StringAlignmentCenter);
            write(g, item.sub, *label, RectF(cx - 35 * s, 46 * s, 70 * s, 15 * s), p.muted, StringAlignmentCenter);
            continue;
        }
        if (item.fps)
        {
            write(g, item.value, *big, RectF(cx - 35 * s, 9 * s, 70 * s, 34 * s), p.ink, StringAlignmentCenter);
            write(g, item.sub.empty() ? L"FPS" : L"FPS " + item.sub, *label, RectF(cx - 35 * s, 46 * s, 70 * s, 15 * s),
                  p.muted, StringAlignmentCenter);
            continue;
        }
        ring(g, slot, 3 * s, item.percent, p);
        write(g, item.percent < 0 ? L"–" : std::to_wstring(item.percent), *value, slot, p.ink, StringAlignmentCenter);
        std::wstring caption = item.label + (item.sub.empty() ? L"" : L" " + item.sub);
        write(g, caption, *label, RectF(cx - 35 * s, 46 * s, 70 * s, 15 * s), p.muted, StringAlignmentCenter);
    }
}
static void drawPill(Graphics &g, Frame f, float s, const Palette &p)
{
    if (ringStyle)
        drawRings(g, f, s, p);
    else
        drawZebar(g, f, s, p);
}
static void drawCard(Graphics &g, Frame f, float s, const Palette &p)
{
    auto list = tiles();
    float w = static_cast<float>(f.w), h = static_cast<float>(f.h);
    fillRounded(g, RectF(.5f, .5f, w - 1, h - 1), 16 * s, p.surface, p.edge, std::max(1.f, s));
    auto tag = font(9 * s, false), number = font(18 * s, true), fine = font(10 * s, false), head = font(11 * s, true);
    float y = 8 * s;
    if (memoryCard)
    {
        RectF box(8 * s, y, w - 16 * s, 44 * s);
        fillRounded(g, box, 10 * s, p.tile, p.edge, 0);
        SolidBrush dot(p.accent);
        g.FillEllipse(&dot, box.X + 10 * s, box.Y + 11 * s, 5 * s, 5 * s);
        write(g, L"SYSTEM MEMORY", *tag, RectF(box.X + 20 * s, box.Y + 5 * s, box.Width / 2, 16 * s), p.muted,
              StringAlignmentNear);
        write(g, memoryValue, *head, RectF(box.X + box.Width / 2, box.Y + 5 * s, box.Width / 2 - 10 * s, 16 * s),
              p.ink, StringAlignmentFar);
        dots(g, box.X + 10 * s, box.Y + 31 * s, box.Width - 20 * s, 28, memoryPercent, 1.8f * s, p);
        y += 50 * s;
    }
    int cols = grid ? 2 : std::max(static_cast<int>(list.size()), 1);
    for (size_t i = 0; i < list.size(); ++i)
    {
        const Item &item = *list[i];
        float x = 8 * s + (i % cols) * 104 * s, top = y + (i / cols) * 60 * s;
        RectF box(x, top, 98 * s, 54 * s);
        fillRounded(g, box, 10 * s, p.tile, p.edge, 0);
        wchar_t index[8];
        swprintf_s(index, L"%02d", static_cast<int>(i) + 1);
        write(g, index, *tag, RectF(x + 8 * s, top + 5 * s, 18 * s, 12 * s), p.accent, StringAlignmentNear);
        write(g, item.label, *tag, RectF(x + 26 * s, top + 5 * s, 60 * s, 12 * s), p.muted, StringAlignmentNear);
        write(g, item.value, *number, RectF(x + 8 * s, top + 17 * s, 84 * s, 22 * s),
              item.percent >= 0 ? level(item.percent, p) : p.ink, StringAlignmentNear);
        if (!item.sub.empty())
            write(g, item.sub, *fine, RectF(x + 8 * s, top + 22 * s, 82 * s, 14 * s), p.muted, StringAlignmentFar);
        if (item.fps)
            write(g, item.extra, *fine, RectF(x + 8 * s, top + 38 * s, 82 * s, 14 * s), p.muted, StringAlignmentNear);
        else if (!item.clock)
            dots(g, x + 8 * s, top + 46 * s, 82 * s, 12, item.percent, 1.5f * s, p);
    }
}
// RTSS keeps loaded images on a 1024x512 sheet; `<LI=file>` loads a PNG of that size and
// `<I=w,h,0,0,w,h>` draws the top-left w x h region at that size. We paint the same pill or card the
// native window would show onto the sheet, so exclusive-fullscreen games get the real design.
static bool rtssImage(std::string &text)
{
    static std::string cached;
    static std::wstring cachedSignature, lastFile;
    static int serial;
    const float s = 1.25f;
    const int pad = 14;
    Frame frame = measure(s);
    if (frame.w <= 0 || frame.h <= 0 || frame.w + pad > 1024 || frame.h + pad > 512)
        return false;
    rtssBoxW = frame.w + pad;
    rtssBoxH = frame.h + pad;
    std::wstring signature = std::to_wstring(frame.w) + L"x" + std::to_wstring(frame.h) + L"z" +
                             std::to_wstring(rtssPixel) + (cardStyle ? L"c" : ringStyle ? L"r" : L"p") + (grid ? L"g" : L"s") +
                             (memoryCard ? L"m" : L"-") + memoryValue + std::to_wstring(memoryPercent);
    for (const auto &item : items)
        signature += L"|" + item.label + item.value + item.sub + std::to_wstring(item.percent);
    if (signature == cachedSignature && !cached.empty())
    {
        text = cached;
        return true;
    }
    UINT count = 0, bytes = 0;
    GetImageEncodersSize(&count, &bytes);
    if (!count || !bytes)
        return false;
    std::vector<BYTE> raw(bytes);
    auto *encoders = reinterpret_cast<ImageCodecInfo *>(raw.data());
    GetImageEncoders(count, bytes, encoders);
    CLSID png{};
    bool found = false;
    for (UINT i = 0; i < count && !found; i++)
        if (wcscmp(encoders[i].MimeType, L"image/png") == 0)
            png = encoders[i].Clsid, found = true;
    if (!found)
        return false;

    HIGHCONTRASTW contrast{sizeof(contrast)};
    SystemParametersInfoW(SPI_GETHIGHCONTRAST, sizeof(contrast), &contrast, 0);
    {
        Bitmap sheet(1024, 512, PixelFormat32bppARGB);
        Graphics g(&sheet);
        g.SetSmoothingMode(SmoothingModeAntiAlias);
        g.SetTextRenderingHint(TextRenderingHintAntiAlias);
        g.Clear(Color(0, 0, 0, 0));
        Palette colors = palette((contrast.dwFlags & HCF_HIGHCONTRASTON) != 0);
        g.TranslateTransform(static_cast<REAL>(pad), static_cast<REAL>(pad)); // breathing room from the screen corner
        if (cardStyle)
            drawCard(g, frame, s, colors);
        else
            drawPill(g, frame, s, colors);
        g.Flush(FlushIntentionSync);
        // A fresh name per picture, because RTSS keeps a loaded file by its name.
        wchar_t dir[MAX_PATH];
        DWORD n = GetTempPathW(MAX_PATH, dir);
        if (!n || n >= MAX_PATH)
            return false;
        std::wstring file = std::wstring(dir) + L"hilt-rtss-" + std::to_wstring(GetCurrentProcessId()) + L"-" +
                            std::to_wstring(++serial) + L".png";
        if (sheet.Save(file.c_str(), &png, nullptr) != Ok)
            return false;
        if (!lastFile.empty())
            DeleteFileW(lastFile.c_str());
        lastFile = file;
        std::string path(file.size(), '\0');
        int len = WideCharToMultiByte(CP_ACP, 0, file.c_str(), -1, &path[0], static_cast<int>(path.size()) + 1,
                                      nullptr, nullptr);
        if (len <= 0)
            return false;
        path.resize(len - 1);
        bool plain = path.find_first_of("(),<>") == std::string::npos;
        // RTSS multiplies the destination size by its OSD zoom, so ask for size / zoom and the sharp
        // full-resolution sheet lands on screen at exactly the size we painted it.
        int w = frame.w + pad, h = frame.h + pad, z = static_cast<int>(rtssPixel);
        cached = "<LI=" + (plain ? path : "\"" + path + "\"") + "><I=" + std::to_string((w + z - 1) / z) + "," +
                 std::to_string((h + z - 1) / z) + ",0,0," + std::to_string(w) + "," + std::to_string(h) + ">";
    }
    cachedSignature = signature;
    text = cached;
    return true;
}
static void updateHud(HMONITOR monitor)
{
    MONITORINFO mi{sizeof(mi)};
    if (!GetMonitorInfoW(monitor, &mi))
        return;
    if (rtssPublish())
    {
        if (hud) // RTSS is drawing, so a second copy in our own window would only double up
        {
            DestroyWindow(hud);
            hud = nullptr;
            lastSignature.clear();
        }
        return;
    }
    rtssRelease();
    if (!hud)
    {
        hud = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST |
                                  WS_EX_TOOLWINDOW,
                              L"HiltNativeHud", L"Hilt game HUD", WS_POPUP, mi.rcMonitor.left, mi.rcMonitor.top,
                              1, 1, nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
        if (!hud)
            return;
    }
    sample();
    float s = GetDpiForWindow(hud) / 96.f;
    Frame frame = measure(s);
    if (frame.w <= 0 || frame.h <= 0)
    {
        ShowWindow(hud, SW_HIDE);
        lastSignature.clear();
        return;
    }
    int margin = static_cast<int>(12 * s);
    int x = position.find(L"left") != position.npos     ? mi.rcMonitor.left + margin
            : position.find(L"center") != position.npos ? (mi.rcMonitor.left + mi.rcMonitor.right - frame.w) / 2
                                                        : mi.rcMonitor.right - frame.w - margin;
    int y = position.find(L"bottom") == 0 ? mi.rcMonitor.bottom - margin - frame.h : mi.rcMonitor.top + margin;
    HIGHCONTRASTW contrast{sizeof(contrast)};
    SystemParametersInfoW(SPI_GETHIGHCONTRAST, sizeof(contrast), &contrast, 0);
    bool accessible = (contrast.dwFlags & HCF_HIGHCONTRASTON) != 0;
    std::wstring signature = std::to_wstring(x) + L"," + std::to_wstring(y) + L"," + std::to_wstring(frame.w) + L"x" +
                             std::to_wstring(frame.h) + (cardStyle ? L"c" : ringStyle ? L"r" : L"p") + (grid ? L"g" : L"s") +
                             (accessible ? L"a" : L"n") + (memoryCard ? L"m" : L"-") + memoryValue +
                             std::to_wstring(memoryPercent);
    for (const auto &item : items)
        signature += L"|" + item.label + item.value + item.sub + std::to_wstring(item.percent);
    if (signature == lastSignature)
        return;
    lastSignature = signature;

    HDC screen = GetDC(nullptr);
    HDC memory = CreateCompatibleDC(screen);
    BITMAPINFO info{};
    info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth = frame.w;
    info.bmiHeader.biHeight = -frame.h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    void *bits = nullptr;
    HBITMAP dib = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &bits, nullptr, 0);
    if (dib && bits)
    {
        HGDIOBJ old = SelectObject(memory, dib);
        {
            Bitmap bitmap(frame.w, frame.h, frame.w * 4, PixelFormat32bppPARGB, static_cast<BYTE *>(bits));
            Graphics g(&bitmap);
            g.SetSmoothingMode(SmoothingModeAntiAlias);
            g.SetTextRenderingHint(TextRenderingHintAntiAlias);
            g.Clear(Color(0, 0, 0, 0));
            Palette colors = palette(accessible);
            if (cardStyle)
                drawCard(g, frame, s, colors);
            else
                drawPill(g, frame, s, colors);
            g.Flush(FlushIntentionSync);
        }
        SetWindowPos(hud, HWND_TOPMOST, x, y, frame.w, frame.h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        POINT at{x, y}, from{0, 0};
        SIZE size{frame.w, frame.h};
        BLENDFUNCTION blend{AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
        UpdateLayeredWindow(hud, screen, &at, &size, memory, &from, 0, &blend, ULW_ALPHA);
        SelectObject(memory, old);
    }
    if (dib)
        DeleteObject(dib);
    DeleteDC(memory);
    ReleaseDC(nullptr, screen);
}
static void startDesktop(ULONGLONG now)
{
    if (desktop && WaitForSingleObject(desktop, 0) == WAIT_OBJECT_0)
    {
        CloseHandle(desktop);
        desktop = nullptr;
    }
    if (!desktop && now >= nextLaunch)
    {
        nextLaunch = now + 3000;
        STARTUPINFOW si{sizeof(si)};
        PROCESS_INFORMATION pi{};
        std::wstring cmd = L"\"" + desktopExe.wstring() + L"\" \"" + root.wstring() + L"\" " +
                           std::to_wstring(GetCurrentProcessId());
        if (CreateProcessW(desktopExe.c_str(), cmd.data(), nullptr, nullptr, FALSE, 0, nullptr, nullptr, &si,
                           &pi))
        {
            CloseHandle(pi.hThread);
            desktop = pi.hProcess;
        }
    }
    if (pending)
    {
        if (HWND d = FindWindowW(nullptr, desktopTitle))
        {
            PostMessageW(d, Control + pending, 0, 0);
            pending = 0;
        }
    }
}
static void tick()
{
    auto now = GetTickCount64();
    if (owner && WaitForSingleObject(owner, 0) == WAIT_OBJECT_0)
    {
        PostQuitMessage(0);
        return;
    }
    if (now >= nextConfig)
    {
        loadConfig();
        nextConfig = now + 5000;
    }
    HMONITOR mon = nullptr;
    bool display = true;
    int result = classify(display, mon);
    if (result == 1)
    {
        lastGame = now;
        gameMonitor = mon;
        showInGame = display;
    }
    bool next = result == 1 || (gaming && (result < 0 || now - lastGame < 1500));
    bool preview = now < previewUntil;
    // The frame-timing session only runs while a game is in front, the HUD is shown and FPS is switched on.
    if (gaming && !overlayHidden && showInGame && hudEnabled && visibleMetric(L"fps"))
    {
        fpsmon::follow(lastGamePid);
        fpsmon::start();
    }
    else
        fpsmon::stop();
    if (next != gaming)
    {
        gaming = next;
        nextSample = 0;
        if (gaming)
        {
            std::ofstream(root / L"gaming") << "1";
        }
        else
            DeleteFileW((root / L"gaming").c_str());
    }
    if (gaming || preview)
    {
        // A preview only shows the HUD; the desktop bar is closed for real games only.
        if (gaming)
            if (HWND d = FindWindowW(nullptr, desktopTitle))
                PostMessageW(d, Control + 1, 0, 0);
        if (!overlayHidden && (preview || showInGame) && now >= nextSample)
        {
            nextSample = now + (visibleMetric(L"fps") ? 1000 : 1500); // FPS reads better refreshed every second
            updateHud(preview ? MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY)
                              : gameMonitor);
        }
        else if (overlayHidden || (!preview && !showInGame))
            releaseHud();
    }
    else
    {
        releaseHud();
        if (desktopEnabled || pending) startDesktop(now);
    }
}
static LRESULT CALLBACK controlProc(HWND w, UINT m, WPARAM wp, LPARAM lp)
{
    if ((m == WM_HOTKEY && wp == 1) || m == Control + 7)
    {
        overlayHidden = !overlayHidden;
        nextSample = 0;
        tick();
        if (HWND d = FindWindowW(nullptr, desktopTitle))
            PostMessageW(d, Control + 7, 0, 0);
        return 0;
    }
    if (m == Control + 10) return 4; // Desktop preview and screen-edge preferences.
    if (m == Control + 8)
        return (overlayHidden || !desktopEnabled ? 1 : 0) | (shortcutReady ? 2 : 0) | (desktopEnabled && overlayHidden ? 4 : 0);
    if (m == WM_TIMER)
    {
        tick();
        return 0;
    }
    if (m == Control + 1 || m == WM_CLOSE)
    {
        PostQuitMessage(0);
        return 0;
    }
    if (m >= Control + 2 && m <= Control + 4)
    {
        pending = m - Control;
        startDesktop(GetTickCount64());
        return 0;
    }
    if (m == Control + 5)
    {
        previewUntil = GetTickCount64() + 4000;
        nextSample = 0;
        lastSignature.clear();
        tick();
        return 0;
    }
    if (m == Control + 6)
    {
        loadConfig(true);
        if (HWND d = FindWindowW(nullptr, desktopTitle))
            PostMessageW(d, Control + 6, 0, 0);
        nextSample = 0;
        lastSignature.clear();
        tick();
        return 0;
    }
    return DefWindowProcW(w, m, wp, lp);
}
static void loadFonts()
{
    privateFonts = new PrivateFontCollection();
    auto fontPath = root / L"GeistMono-Medium.ttf";
    if (privateFonts->AddFontFile(fontPath.c_str()) == Ok)
    {
        int found = 0;
        FontFamily families[4];
        if (privateFonts->GetFamilies(4, families, &found) == Ok && found > 0)
            mono = families[0].Clone();
    }
    if (!mono || !mono->IsAvailable())
        mono = new FontFamily(L"Consolas");
}
int WINAPI wWinMain(HINSTANCE instance, HINSTANCE, LPWSTR, int)
{
    int count = 0;
    auto argv = CommandLineToArgvW(GetCommandLineW(), &count);
    if (count != 4)
    {
        LocalFree(argv);
        return 2;
    }
    root = argv[1];
    desktopExe = argv[2];
    DWORD parent = wcstoul(argv[3], nullptr, 10);
    LocalFree(argv);
    if (parent)
    {
        owner = OpenProcess(SYNCHRONIZE, FALSE, parent);
        if (!owner)
            return 1;
    }
    HANDLE lock = CreateMutexW(nullptr, TRUE, L"Local\\Hilt.NativeOverlaySupervisor");
    if (!lock || GetLastError() == ERROR_ALREADY_EXISTS)
        return 0;
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    GdiplusStartupInput startup;
    if (GdiplusStartup(&gdiToken, &startup, nullptr) != Ok)
        return 1;
    loadFonts();
    WNDCLASSW cls{};
    cls.hInstance = instance;
    cls.lpszClassName = controllerClass;
    cls.lpfnWndProc = controlProc;
    RegisterClassW(&cls);
    cls.lpszClassName = L"HiltNativeHud";
    cls.lpfnWndProc = hudProc;
    RegisterClassW(&cls);
    controller = CreateWindowExW(WS_EX_TOOLWINDOW, controllerClass, L"Hilt overlay controller", WS_POPUP, 0, 0,
                                 0, 0, nullptr, nullptr, instance, nullptr);
    if (!controller)
        return 1;
    DeleteFileW((root / L"gaming").c_str());
    {
        wchar_t self[MAX_PATH];
        if (GetModuleFileNameW(nullptr, self, MAX_PATH))
        {
            // UTF-8, because the Hilt app reads this file to see which build is running.
            int n = WideCharToMultiByte(CP_UTF8, 0, self, -1, nullptr, 0, nullptr, nullptr);
            std::string utf8(n > 0 ? n - 1 : 0, '\0');
            if (n > 1)
                WideCharToMultiByte(CP_UTF8, 0, self, -1, utf8.data(), n, nullptr, nullptr);
            std::ofstream(root / L"running-runtime", std::ios::binary) << utf8;
        }
    }
    shortcutReady = RegisterHotKey(controller, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'H') != FALSE;
    tick();
    SetTimer(controller, 1, 700, nullptr);
    MSG msg;
    while (GetMessageW(&msg, nullptr, 0, 0) > 0)
    {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    if (HWND d = FindWindowW(nullptr, desktopTitle))
        PostMessageW(d, Control + 1, 0, 0);
    if (desktop)
        CloseHandle(desktop);
    fpsmon::stop(); // a real-time trace session outlives its process unless it is stopped
    releaseHud();
    if (shortcutReady) UnregisterHotKey(controller, 1);
    DestroyWindow(controller);
    DeleteFileW((root / L"gaming").c_str());
    delete mono;
    delete privateFonts;
    GdiplusShutdown(gdiToken);
    if (owner)
        CloseHandle(owner);
    CloseHandle(lock);
    return 0;
}
