// What Bar asks of the BatteryHub drivers. The order of the drivers, the second look at a device that did
// not answer and the rules for keeping a reading are those of BatteryHub (src/devices.cpp, src/main.cpp).
#include "battery_state.h"
#include "device_prefs.h"
#include "devices.h"
#include "drivers/drivers.h"
#include "hid.h"

#include <algorithm>
#include <cstdio>
#include <cwctype>

namespace {

constexpr std::uint64_t kPollMs = 30 * 1000;

struct Entry {
    DeviceStatus st;
    battery_state::Reading reading;
    std::uint64_t seen = 0;
};
std::map<std::wstring, Entry> g_entries;
battery_state::ChargeSmoother g_smoother;
size_t g_lastCount = 0;

struct PollResult {
    DevicePollSnapshot snapshot;
    std::set<std::pair<USHORT, USHORT>> presentUsb;
};

std::wstring Lower(std::wstring s) {
    for (auto& ch : s) ch = (wchar_t)towlower(ch);
    return s;
}

bool IsBluetoothHidPath(const std::wstring& path) {
    const std::wstring p = Lower(path);
    return p.find(L"{00001124-0000-1000-8000-00805f9b34fb}") != std::wstring::npos ||
           p.find(L"{00001812-0000-1000-8000-00805f9b34fb}") != std::wstring::npos;
}

bool IsBluetoothVia(const std::wstring& via) {
    const std::wstring v = Lower(via);
    return v.find(L"bluetooth") != std::wstring::npos || v.find(L"phone") != std::wstring::npos;
}

bool IsCableVia(const std::wstring& via) {
    const std::wstring v = Lower(via);
    return v.find(L"cable") != std::wstring::npos || v.find(L"usb") != std::wstring::npos;
}

bool IsHexChar(wchar_t c) {
    return (c >= L'0' && c <= L'9') || (c >= L'a' && c <= L'f') || (c >= L'A' && c <= L'F');
}

bool ContainsHex4(const std::wstring& key, USHORT pid) {
    const std::wstring k = Lower(key);
    const std::wstring needle = Lower(Hex4(pid));
    size_t pos = 0;
    while ((pos = k.find(needle, pos)) != std::wstring::npos) {
        const bool leftOk = pos == 0 || !IsHexChar(k[pos - 1]);
        const bool rightOk = pos + needle.size() >= k.size() || !IsHexChar(k[pos + needle.size()]);
        if (leftOk && rightOk) return true;
        pos += needle.size();
    }
    return false;
}

PollResult Poll() {
    PollResult result;
    DevicePollSnapshot& snapshot = result.snapshot;
    PollContext ctx;
    auto inventory = EnumHidInventory();
    ctx.colls = std::move(inventory.colls);
    snapshot.presentTransports = std::move(inventory.presentTransports);
    snapshot.inventoryComplete = inventory.complete;
    PollSinowealthReceiver(ctx);
    PollGlorious(ctx);
    PollGloriousModelI2(ctx);  // Model I 2 Wireless: passive frames on 093A:821D, no query
    PollAula(ctx);       // before Kysona (shares the 3554 vendor id) and SONiX (shares 05AC:024F)
    PollAulaMouse(ctx);
    PollAulaHeadset(ctx);
    PollEweadn(ctx);     // BeiYing mice: EWEADN S9 on 372E:1026/1033/103D/1055 receivers or 1027/1029/105E/108D cables, RK M3 on 1019 / 102A, RK MG5 on 103F (AULA keeps 106C)
    PollDareu(ctx);
    PollPiao(ctx);       // IPI PIAO mouse on 372E:1014 receiver (and wired 1015/1028/1056)
    PollZenith(ctx);
    PollDarmoshark(ctx);
    PollDarmosharkNrf(ctx);
    PollWaizowlOgm(ctx);
    PollAtkSerial(ctx);  // before Kysona, which shares the ATK vendor id
    PollAtkMercury(ctx); // before Kysona, which must not send mouse queries to the Mercury receiver
    PollAtkKeyboard(ctx);
    PollRedragonEvision(ctx);
    PollPulsar(ctx);     // before Kysona, which also scans the 3710 vendor id
    PollAtkBitmouse(ctx);  // before Kysona, which would probe the NK dongle with the wrong protocol
    PollChimera(ctx);      // Chimera V2 mouse (3554:F512), before Kysona which shares the 3554 vendor id
    PollHub5565Headsets(ctx);  // ATK N9 V2 headsets (373B), before Kysona, which would send them mouse frames
    PollHecateG5mPro(ctx);
    PollKysona(ctx);
    PollKeychron(ctx);
    PollIChipKeyboard(ctx);
    PollCherry(ctx);
    PollNuphy(ctx);
    PollWobkey(ctx);
    PollNuphyHalo96(ctx);
    PollCrociris(ctx);
    PollXiberia(ctx);
    PollArbiter(ctx);    // before Lamzu, which shares the 373E vendor id
    PollLamzu(ctx);
    PollEndgame(ctx);
    PollEndgameWe(ctx);
    PollVaxee(ctx);
    PollWlmouse(ctx);
    PollFinalmouse(ctx);
    PollScyrox(ctx);
    PollPwnage(ctx);     // PUC Pro Symm 3 Wireless Mouse (3662:2012), read-only report 08 battery query
    PollNinjutso(ctx);
    PollSprime(ctx);
    PollRawm(ctx);
    PollBloody(ctx);
    PollAkko(ctx);
    PollAkkoKeyboard(ctx);
    PollRongyuan(ctx);
    PollVgnTurbo(ctx);   // VGN Dragonfly Turbo (391D kc2), before the VGN client
    PollVgnClient(ctx);  // VGN: after the drivers that already claim VGN ids (320F ATK keyboards, 3554 Kysona/AULA, 3151 Rongyuan)
    PollAulaF99Max(ctx);  // before SONiX: the F99 MAX shares 05AC:024F but answers a different query
    PollSonix(ctx);
    PollSonixFefc(ctx);
    PollAjazzAj200p(ctx);
    PollHecateG5(ctx);
    PollFnatic(ctx);
    PollEweadnX23(ctx);
    PollViaDongle(ctx);
    PollSemico(ctx);
    PollAjazzAk992(ctx);
    PollSonyInzone(ctx);
    PollPlayStationLink(ctx);
    PollFractal(ctx);
    PollJabra(ctx);
    PollJbl(ctx);
    PollIkf(ctx);
    PollRog(ctx);
    PollZowie(ctx);
    PollRoyalKludge(ctx);
    PollMchose(ctx);
    PollMchoseA5(ctx);
    PollRapoo(ctx);
    PollAreson(ctx);
    PollMchoseG3(ctx);
    PollMsi(ctx);
    PollMachenike(ctx);  // before Ajazz in PollMiscMice, which shares the L7's 248A vendor id
    PollNiceboy(ctx);    // exact 248A:FA02 match, also before the Ajazz / Delux pollers
    PollMchoseModern(ctx);
    PollXiaomi(ctx);  // exact Xiaomi 2717:50FC match
    PollMchoseHeadset(ctx);
    PollMchoseV9Pro(ctx);
    PollMchoseV9Turbo(ctx);  // V9 Turbo family: bare frame, not the MC one above
    PollVgn(ctx);
    PollMchoseKeyboard(ctx);  // 3837:3033 receiver, before the generic fallbacks
    PollMiscMice(ctx);
    PollFantech(ctx);
    PollRaigor(ctx);
    PollDexp(ctx);  // exact 32C2:0027 match
    PollGamebooster(ctx);  // exact 36A4 / B6A4:4000 / 4001 match
    PollSolakaka(ctx);  // exact ELAN 04F3:026E / 026F match
    PollRazerHeadsets(ctx);  // before the generic Razer driver, which shares the vendor id
    PollRazerKrakenV3Pro(ctx);  // likewise
    PollBarracudaPro(ctx);   // before the generic Razer driver as well
    PollHyperX(ctx);
    PollLogitechG435(ctx);  // before the HID++ driver, which shares the vendor id
    PollLogitechG435Acb(ctx);  // likewise
    PollGraphite(ctx);  // same 4C4A:4155 receiver as the G435; claims only when the headset answers
    PollLogitechG435Jieli(ctx);
    PollLogitechG735(ctx);  // likewise
    PollLogitechCenturion(ctx);  // likewise
    PollLogitechG321(ctx);  // likewise
    PollAstro(ctx);
    PollLogitech(ctx);
    PollRazer(ctx);
    PollSteelSeriesElite(ctx);
    PollSteelSeriesOmni(ctx);
    PollSteelSeries(ctx);
    PollAudeze(ctx);
    PollEndorfy(ctx);
    PollTurtleBeach(ctx);
    PollRoccat(ctx);
    PollAkg(ctx);
    PollNzxt(ctx);
    PollPlantronics(ctx);
    PollScuf(ctx);
    PollCorsair(ctx);
    PollCoolerMaster(ctx);
    PollPlayStation(ctx);
    PollSwitchPro(ctx);
    PollSteamController(ctx);
    PollGameSir(ctx);
    PollFlydigi(ctx);
    PollGameSirCyclone(ctx);
    PollGameSirSapjoy(ctx);  // Tarantula Pro / NovaPro: SAPJoy device info on FF A0 (Nova and Cyclone 2 above keep their ids)
    PollGameSirBle(ctx);  // Cyclone Pro: battery over BLE; claims its dongle before the XInput fallback
    Poll8BitDo(ctx);
    PollBeitong(ctx);  // before the XInput fallback, which only sees the receiver as wired
    PollMojhon(ctx);   // likewise
    PollSonyPulse3d(ctx);
    PollAirPods(ctx);  // before the Bluetooth fallback, which has no level for AirPods
    PollPhoneLink(ctx);
    PollGalaxyBuds(ctx);  // before the Bluetooth fallback, which skips devices already listed by name
    PollNothingEar(ctx);  // before the Bluetooth fallback, which skips devices already listed by name
    PollSonyHeadphones(ctx);  // before the Bluetooth fallback, which skips devices already listed by name
    PollMotoBuds(ctx);    // likewise
    PollMarshall(ctx);    // EMBERTON II: Windows has no level for it; before the Bluetooth fallback as well
    PollSoundcore(ctx);   // before the Bluetooth fallback: works even with Hands-Free AG disabled
    PollMoondrop(ctx);
    PollDarkrim(ctx);
    PollZhuAudio(ctx);
    PollAlienware(ctx);
    PollMaono(ctx);  // MAONO PD200W receiver (352F:040E), experimental battery query
    PollPressPlayIcarus(ctx);
    PollMl903Nearlink(ctx);
    PollKnownReceivers(ctx);  // after the vendor drivers: exact ids that use a shared protocol
    PollHidBatteryClass(ctx);
    PollHeadsetControl(ctx);
    PollJblSpeaker(ctx);  // before the Bluetooth fallback, which skips devices already listed by name
    PollBluetooth(ctx);   // before the generic HID check: Windows' own level wins for the same device
    PollGenericHid(ctx);
    PollAutoDetect(ctx);  // after every vendor driver and the standard battery check: shared protocol families
    PollArmorX(ctx);  // claims 045E:0B12 so the Xbox fallback skips the dongle's fake "Full" (PR #145)
    PollXInput(ctx);
    PollUnsupported(ctx);  // menu only: "No battery info"
    TagBluetoothControllers(ctx);  // for "Disconnect idle Bluetooth controllers"
    for (const auto& c : ctx.colls) {
        if (!c.vid || !c.pid || IsBluetoothHidPath(c.path)) continue;
        if (ctx.btContainers.count(HidContainer(c.path))) continue;
        result.presentUsb.insert({ c.vid, c.pid });
    }
    // Drivers that recognise a plugged-in USB receiver whose device is off or asleep often claim
    // the product without pushing an entry to ctx.out (e.g. Kysona/Pulsar, Corsair, Bloody, Rawm).
    // Synthesize a disconnected placeholder so Settings can list it as "Battery not reported".
    const size_t driverOutCount = ctx.out.size();
    for (auto [vid, pid] : ctx.claimed) {
        if (!result.presentUsb.count({ vid, pid })) continue;
        bool represented = false;
        for (size_t i = 0; i < driverOutCount; ++i) {
            const auto& s = ctx.out[i];
            if ((s.vid == vid && s.pid == pid) || ((s.vid == 0 || s.vid == vid) && ContainsHex4(s.key, pid))) {
                represented = true;
                break;
            }
        }
        if (represented) continue;
        DeviceKind kind = KindFromCollections(ctx.colls, vid, pid);
        // If the same vendor/kind is already live over a USB cable, this claimed receiver is its paired dongle.
        bool onCable = false;
        for (size_t i = 0; i < driverOutCount; ++i) {
            const auto& s = ctx.out[i];
            if (s.connected && s.vid == vid && s.kind == kind && IsCableVia(s.via)) {
                onCable = true;
                break;
            }
        }
        if (onCable) continue;
        std::wstring name;
        for (const auto& c : ctx.colls) {
            if (c.vid != vid || c.pid != pid || IsBluetoothHidPath(c.path)) continue;
            if (ctx.btContainers.count(HidContainer(c.path))) continue;
            name = HidProduct(c);
            if (!name.empty()) break;
        }
        if (name.empty()) continue;
        DeviceStatus s;
        s.key = L"receiver:" + Hex4(vid) + L":" + Hex4(pid);
        s.name = name;
        s.kind = kind != DeviceKind::Other ? kind : GuessKind(name);
        s.via = L"2.4 GHz receiver";
        s.vid = vid;
        s.pid = pid;
        s.connected = false;
        s.percent = -1;
        ctx.out.push_back(std::move(s));
    }
    snapshot.transportOutcomes = std::move(ctx.transportOutcomes);
    snapshot.slotOutcomes = std::move(ctx.slotOutcomes);
    snapshot.devices = DedupeByKey(std::move(ctx.out));
    return result;
}

// A receiver busy with input reports can miss a single question.
PollResult PollWithRetry() {
    PollResult first = Poll();
    bool incomplete = first.snapshot.devices.size() < g_lastCount;
    for (const auto& s : first.snapshot.devices)
        if (!s.rawReportPolicy && !s.retryAfterMs && !s.unsupported && s.connected && !s.asleep && s.percent < 0 && s.levelText.empty())
            incomplete = true;
    if (!incomplete) {
        g_lastCount = first.snapshot.devices.size();
        return first;
    }
    Sleep(250);
    PollResult second = Poll();
    battery_state::MergeRetry(second.snapshot, first.snapshot);
    g_lastCount = second.snapshot.devices.size();
    return second;
}

std::string Utf8(const std::wstring& w) {
    int n = WideCharToMultiByte(CP_UTF8, 0, w.c_str(), (int)w.size(), nullptr, 0, nullptr, nullptr);
    std::string s(n > 0 ? n : 0, 0);
    if (n > 0) WideCharToMultiByte(CP_UTF8, 0, w.c_str(), (int)w.size(), s.data(), n, nullptr, nullptr);
    return s;
}
std::string Quote(const std::wstring& w) {
    std::string out = "\"";
    for (unsigned char c : Utf8(w)) {
        if (c == '"' || c == '\\') { out += '\\'; out += (char)c; }
        else if (c < 0x20) { char b[8]; snprintf(b, sizeof b, "\\u%04x", c); out += b; }
        else out += (char)c;
    }
    return out + "\"";
}
const char* Flag(bool on) { return on ? "true" : "false"; }

std::string Json() {
    using namespace battery_state;
    PollResult polled = PollWithRetry();
    DevicePollSnapshot& poll = polled.snapshot;
    const auto& presentUsb = polled.presentUsb;
    const std::uint64_t now = GetTickCount64();
    std::set<std::wstring> here, names;
    for (auto& s : poll.devices) {
        // Not settled yet: the next look has it.
        if (s.retryAfterMs) continue;
        g_smoother.Apply(s, now);
        Entry& e = g_entries[s.key];
        // A reading from before the second look still counts as one.
        auto prior = poll.priorReports.find(s.cacheIdentity);
        if (prior != poll.priorReports.end()) Observe(e.reading, prior->second, now);
        Observe(e.reading, s, now);
        here.insert(s.key);
        if (s.connected && s.percent >= 0) names.insert(s.name);
        e.st = s;
        e.seen = now;
    }
    for (auto it = g_entries.begin(); it != g_entries.end();) {
        Entry& e = it->second;
        if (!here.count(it->first)) {
            auto what = Missing(e.st, e.reading, poll, e.seen, now, kPollMs, names.count(e.st.name) != 0);
            if (what == MissingAction::Remove || what == MissingAction::Invalidate) {
                it = g_entries.erase(it);
                continue;
            }
            if (what == MissingAction::KeepGrace && e.st.vid && e.st.pid && !presentUsb.count({ e.st.vid, e.st.pid })) {
                it = g_entries.erase(it);
                continue;
            }
            if (what == MissingAction::KeepBound) {
                MarkMissing(e.st, MissingOutcome(e.reading, poll));
            } else if (what == MissingAction::KeepGrace) {
                MarkMissing(e.st, BatteryOutcome::NoResponse);
            }
        }
        ++it;
    }
    // Prefer a real driver entry kept across sleep over a synthesized receiver:VID:PID placeholder.
    std::set<std::pair<USHORT, USHORT>> driverProducts;
    for (const auto& [key, e] : g_entries) {
        if (key.rfind(L"receiver:", 0) != 0 && e.st.vid && e.st.pid) driverProducts.insert({ e.st.vid, e.st.pid });
    }
    for (auto it = g_entries.begin(); it != g_entries.end();) {
        if (it->first.rfind(L"receiver:", 0) == 0 && driverProducts.count({ it->second.st.vid, it->second.st.pid })) {
            it = g_entries.erase(it);
            continue;
        }
        ++it;
    }
    std::string out = "[";
    for (const auto& [key, e] : g_entries) {
        const View v = Resolve(e.st, e.reading, now, kPollMs, true);
        if (v.state == State::Disconnected) {
            const bool usbReceiver = e.st.btContainer.empty() && !IsBluetoothVia(e.st.via) &&
                                     e.st.vid && e.st.pid && presentUsb.count({ e.st.vid, e.st.pid });
            if (!usbReceiver || names.count(e.st.name)) continue;
        }
        const bool live = v.state == State::Current && v.live;
        const int percent = live ? v.percent : -1;
        const bool charging = live && v.charging && !v.full;
        if (out.size() > 1) out += ',';
        out += "{\"key\":" + Quote(key) + ",\"name\":" + Quote(e.st.name) + ",\"kind\":" + std::to_string((int)e.st.kind) +
               ",\"percent\":" + std::to_string(percent) + ",\"charging\":" + Flag(charging) +
               ",\"container\":" + Quote(e.st.btContainer) + "}";
    }
    return out + "]";
}

std::string List() {
    std::wstring out = L"VID:PID    IF  Usage      In  Out Feat  Name\r\n";
    for (const auto& c : EnumHid()) {
        wchar_t line[160];
        swprintf(line, 160, L"%04X:%04X  %2d  %04X:%04X  %3u %3u %3u  ", c.vid, c.pid, c.iface, c.page(), c.usage(), c.inLen(), c.outLen(), c.featLen());
        out += line + HidProduct(c) + L"\r\n";
    }
    return Utf8(out);
}

using Out = void (*)(const char*, size_t, void*);

}  // namespace

// A setting of BatteryHub that is off there as well: reading this headset while it plays can be heard.
bool device_prefs::G435ReadDuringAudio() { return false; }

extern "C" void bar_batteries_poll(Out out, void* to) {
    std::string text = "[]";
    try { text = Json(); } catch (...) {}
    out(text.data(), text.size(), to);
}
extern "C" void bar_batteries_list(Out out, void* to) {
    std::string text;
    try { text = List(); } catch (...) {}
    out(text.data(), text.size(), to);
}
extern "C" void bar_batteries_end() {
    try { ShutdownAirPods(); } catch (...) {}
}
