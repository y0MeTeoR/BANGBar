// What Bar asks of the BatteryHub drivers. The order of the drivers, the second look at a device that did
// not answer and the rules for keeping a reading are those of BatteryHub (src/devices.cpp, src/main.cpp).
#include "battery_state.h"
#include "bridge_policy.h"
#include "device_prefs.h"
#include "devices.h"
#include "drivers/drivers.h"
#include "hid.h"

#include <algorithm>
#include <cstdio>

namespace {

constexpr std::uint64_t kPollMs = 30 * 1000;

bridge_policy::BridgeState g_state;
size_t g_lastCount = 0;

struct PollResult {
    DevicePollSnapshot snapshot;
    std::vector<DeviceStatus> silentReceivers;
    std::set<bridge_policy::ProductId> presentUsb;
};

PollResult Poll() {
    PollResult result;
    DevicePollSnapshot& snapshot = result.snapshot;
    PollContext ctx;
    auto inventory = EnumHidInventory();
    ctx.colls = std::move(inventory.colls);
    snapshot.presentTransports = std::move(inventory.presentTransports);
    snapshot.inventoryComplete = inventory.complete;
    using DriverFn = void (*)(PollContext&);
    const DriverFn drivers[] = {
        PollSinowealthReceiver,
        PollGlorious,
        PollGloriousModelI2,  // Model I 2 Wireless: passive frames on 093A:821D, no query
        PollAula,             // before Kysona (shares the 3554 vendor id) and SONiX (shares 05AC:024F)
        PollAulaMouse,
        PollAulaHeadset,
        PollEweadn,           // BeiYing mice: EWEADN S9 on 372E:1026/1033/103D/1055 receivers or 1027/1029/105E/108D cables, RK M3 on 1019 / 102A, RK MG5 on 103F (AULA keeps 106C)
        PollDareu,
        PollPiao,             // IPI PIAO mouse on 372E:1014 receiver (and wired 1015/1028/1056)
        PollZenith,
        PollDarmoshark,
        PollDarmosharkNrf,
        PollWaizowlOgm,
        PollAtkSerial,        // before Kysona, which shares the ATK vendor id
        PollAtkMercury,       // before Kysona, which must not send mouse queries to the Mercury receiver
        PollAtkKeyboard,
        PollRedragonEvision,
        PollPulsar,           // before Kysona, which also scans the 3710 vendor id
        PollAtkBitmouse,      // before Kysona, which would probe the NK dongle with the wrong protocol
        PollChimera,          // Chimera V2 mouse (3554:F512), before Kysona which shares the 3554 vendor id
        PollHub5565Headsets,  // ATK N9 V2 headsets (373B), before Kysona, which would send them mouse frames
        PollHecateG5mPro,
        PollKysona,
        PollKeychron,
        PollIChipKeyboard,
        PollCherry,
        PollNuphy,
        PollWobkey,
        PollNuphyHalo96,
        PollCrociris,
        PollXiberia,
        PollArbiter,          // before Lamzu, which shares the 373E vendor id
        PollLamzu,
        PollEndgame,
        PollEndgameWe,
        PollVaxee,
        PollWlmouse,
        PollFinalmouse,
        PollScyrox,
        PollPwnage,           // PUC Pro Symm 3 Wireless Mouse (3662:2012), read-only report 08 battery query
        PollNinjutso,
        PollSprime,
        PollRawm,
        PollBloody,
        PollAkko,
        PollAkkoKeyboard,
        PollRongyuan,
        PollVgnTurbo,         // VGN Dragonfly Turbo (391D kc2), before the VGN client
        PollVgnClient,        // VGN: after the drivers that already claim VGN ids (320F ATK keyboards, 3554 Kysona/AULA, 3151 Rongyuan)
        PollAulaF99Max,       // before SONiX: the F99 MAX shares 05AC:024F but answers a different query
        PollSonix,
        PollSonixFefc,
        PollAjazzAj200p,
        PollHecateG5,
        PollFnatic,
        PollEweadnX23,
        PollViaDongle,
        PollSemico,
        PollAjazzAk992,
        PollSonyInzone,
        PollPlayStationLink,
        PollFractal,
        PollJabra,
        PollJbl,
        PollIkf,
        PollRog,
        PollZowie,
        PollRoyalKludge,
        PollMchose,
        PollMchoseA5,
        PollRapoo,
        PollAreson,
        PollMchoseG3,
        PollMsi,
        PollMachenike,        // before Ajazz in PollMiscMice, which shares the L7's 248A vendor id
        PollNiceboy,          // exact 248A:FA02 match, also before the Ajazz / Delux pollers
        PollMchoseModern,
        PollXiaomi,           // exact Xiaomi 2717:50FC match
        PollMchoseHeadset,
        PollMchoseV9Pro,
        PollMchoseV9Turbo,    // V9 Turbo family: bare frame, not the MC one above
        PollVgn,
        PollMchoseKeyboard,   // 3837:3033 receiver, before the generic fallbacks
        PollMiscMice,
        PollFantech,
        PollRaigor,
        PollDexp,             // exact 32C2:0027 match
        PollGamebooster,      // exact 36A4 / B6A4:4000 / 4001 match
        PollSolakaka,         // exact ELAN 04F3:026E / 026F match
        PollRazerHeadsets,    // before the generic Razer driver, which shares the vendor id
        PollRazerKrakenV3Pro, // likewise
        PollBarracudaPro,     // before the generic Razer driver as well
        PollHyperX,
        PollLogitechG435,     // before the HID++ driver, which shares the vendor id
        PollLogitechG435Acb,  // likewise
        PollGraphite,         // same 4C4A:4155 receiver as the G435; claims only when the headset answers
        PollLogitechG435Jieli,
        PollLogitechG735,     // likewise
        PollLogitechCenturion,// likewise
        PollLogitechG321,     // likewise
        PollAstro,
        PollLogitech,
        PollRazer,
        PollSteelSeriesElite,
        PollSteelSeriesOmni,
        PollSteelSeries,
        PollAudeze,
        PollEndorfy,
        PollTurtleBeach,
        PollRoccat,
        PollAkg,
        PollNzxt,
        PollPlantronics,
        PollScuf,
        PollCorsair,
        PollCoolerMaster,
        PollPlayStation,
        PollSwitchPro,
        PollSteamController,
        PollGameSir,
        PollFlydigi,
        PollGameSirCyclone,
        PollGameSirSapjoy,    // Tarantula Pro / NovaPro: SAPJoy device info on FF A0 (Nova and Cyclone 2 above keep their ids)
        PollGameSirBle,       // Cyclone Pro: battery over BLE; claims its dongle before the XInput fallback
        Poll8BitDo,
        PollBeitong,          // before the XInput fallback, which only sees the receiver as wired
        PollMojhon,           // likewise
        PollSonyPulse3d,
        PollAirPods,          // before the Bluetooth fallback, which has no level for AirPods
        PollPhoneLink,
        PollGalaxyBuds,       // before the Bluetooth fallback, which skips devices already listed by name
        PollNothingEar,       // before the Bluetooth fallback, which skips devices already listed by name
        PollSonyHeadphones,   // before the Bluetooth fallback, which skips devices already listed by name
        PollMotoBuds,         // likewise
        PollMarshall,         // EMBERTON II: Windows has no level for it; before the Bluetooth fallback as well
        PollSoundcore,        // before the Bluetooth fallback: works even with Hands-Free AG disabled
        PollMoondrop,
        PollDarkrim,
        PollZhuAudio,
        PollAlienware,
        PollMaono,            // MAONO PD200W receiver (352F:040E), experimental battery query
        PollPressPlayIcarus,
        PollMl903Nearlink,
        PollKnownReceivers,   // after the vendor drivers: exact ids that use a shared protocol
        PollHidBatteryClass,
        PollHeadsetControl,
        PollJblSpeaker,       // before the Bluetooth fallback, which skips devices already listed by name
        PollBluetooth,        // before the generic HID check: Windows' own level wins for the same device
        PollGenericHid,
        PollAutoDetect,       // after every vendor driver and the standard battery check: shared protocol families
        PollArmorX,           // claims 045E:0B12 so the Xbox fallback skips the dongle's fake "Full" (PR #145)
        PollXInput,
        PollUnsupported,      // menu only: "No battery info"
    };
    std::set<bridge_policy::ProductId> unrepresentedClaims;
    for (DriverFn fn : drivers) {
        const auto claimedBefore = ctx.claimed;
        const size_t outBefore = ctx.out.size();
        fn(ctx);
        bridge_policy::RecordDriverClaims(claimedBefore, ctx.claimed, ctx.out, outBefore, unrepresentedClaims);
    }
    TagBluetoothControllers(ctx);  // for "Disconnect idle Bluetooth controllers"

    std::map<bridge_policy::ProductId, bridge_policy::ProductInfo> presentUsbInfo;
    for (const auto& c : ctx.colls) {
        if (!c.vid || !c.pid || bridge_policy::IsBluetoothHidPath(c.path)) continue;
        if (ctx.btContainers.count(HidContainer(c.path))) continue;
        const bridge_policy::ProductId vp{ c.vid, c.pid };
        result.presentUsb.insert(vp);
        auto& info = presentUsbInfo[vp];
        info.vid = c.vid;
        info.pid = c.pid;
        if (info.name.empty()) info.name = HidProduct(c);
    }
    for (auto& [vp, info] : presentUsbInfo) {
        DeviceKind kind = KindFromCollections(ctx.colls, vp.first, vp.second);
        info.kind = kind != DeviceKind::Other ? kind : GuessKind(info.name);
    }
    snapshot.transportOutcomes = std::move(ctx.transportOutcomes);
    snapshot.slotOutcomes = std::move(ctx.slotOutcomes);
    snapshot.devices = DedupeByKey(std::move(ctx.out));
    result.silentReceivers = bridge_policy::BuildSilentReceivers(unrepresentedClaims, snapshot.devices, presentUsbInfo);
    return result;
}

// A receiver busy with input reports can miss a single question.
PollResult PollWithRetry() {
    PollResult first = Poll();
    if (!bridge_policy::ShouldRetry(first.snapshot, g_lastCount)) {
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
    PollResult polled = PollWithRetry();
    const std::uint64_t now = GetTickCount64();
    const auto devices = g_state.Step(polled.snapshot, polled.silentReceivers, polled.presentUsb, now, kPollMs);
    std::string out = "[";
    for (const auto& d : devices) {
        if (out.size() > 1) out += ',';
        out += "{\"key\":" + Quote(d.key) + ",\"name\":" + Quote(d.name) + ",\"kind\":" + std::to_string(d.kind) +
               ",\"percent\":" + std::to_string(d.percent) + ",\"charging\":" + Flag(d.charging) +
               ",\"container\":" + Quote(d.container) + "}";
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

// Self-tests for bridge_policy.h (no Win32 / HID calls), invoked by `cargo test -p bar-batteries`.
extern "C" int bar_batteries_run_policy_tests(char* err, size_t errLen) {
    using namespace bridge_policy;
    auto fail = [&](const char* msg) {
        if (err && errLen > 0) snprintf(err, errLen, "%s", msg);
        return 1;
    };
    constexpr std::uint64_t kPoll = 30 * 1000;
    const ProductId kPulsar{ 0x3710, 0x5406 };
    const ProductId kArctis{ 0x1038, 0x2269 };
    const ProductId kRogOmni{ 0x0B05, 0x1ACE };
    const ProductId kAtkCable{ 0x373B, 0x1001 };
    const ProductId kAtkDongle{ 0x373B, 0x1002 };

    auto makeSilent = [](ProductId vp, const wchar_t* name, DeviceKind kind) {
        DeviceStatus s;
        s.key = L"receiver:" + bridge_policy::Hex4(vp.first) + L":" + bridge_policy::Hex4(vp.second);
        s.name = name;
        s.kind = kind;
        s.via = L"2.4 GHz receiver";
        s.vid = vp.first;
        s.pid = vp.second;
        s.connected = false;
        s.percent = -1;
        return s;
    };

    // 1. Read then asleep within graceSec: keeps last level (55%), does NOT report charging, no duplicate receiver.
    {
        BridgeState state;
        DevicePollSnapshot p1;
        DeviceStatus mouse;
        mouse.key = L"kysona:3710:5406";
        mouse.name = L"Pulsar X2 CrazyLight Mini";
        mouse.kind = DeviceKind::Mouse;
        mouse.via = L"2.4 GHz receiver";
        mouse.vid = kPulsar.first;
        mouse.pid = kPulsar.second;
        mouse.connected = true;
        mouse.percent = 55;
        mouse.charging = true;
        mouse.graceSec = 1800;
        p1.devices.push_back(mouse);

        const auto r1 = state.Step(p1, {}, { kPulsar }, 1000, kPoll);
        if (r1.size() != 1 || r1[0].percent != 55 || !r1[0].charging) return fail("1a: initial reading mismatch");

        DevicePollSnapshot p2;  // mouse asleep: driver emitted nothing, silent receiver synthesized
        const auto silent = { makeSilent(kPulsar, L"8K Dongle Gen.2", DeviceKind::Mouse) };
        const auto r2 = state.Step(p2, silent, { kPulsar }, 61000, kPoll);
        if (r2.size() != 1) return fail("1b: expected single entry during grace period");
        if (r2[0].key != L"kysona:3710:5406") return fail("1c: expected driver key during grace period");
        if (r2[0].percent != 55) return fail("1d: expected last known 55% during grace period");
        if (r2[0].charging) return fail("1e: must not report charging in LastKnown");

        // 2. Grace period expired (> 1800s): drops stale 55% and falls back to silent receiver (-1).
        DevicePollSnapshot p3;
        const auto r3 = state.Step(p3, silent, { kPulsar }, 1802000, kPoll);
        if (r3.size() != 1) return fail("2a: expected single silent receiver after grace expiry");
        if (r3[0].key != L"receiver:3710:5406" || r3[0].percent != -1 || r3[0].charging)
            return fail("2b: expected receiver:3710:5406 with percent=-1 after grace expiry");
    }

    // 3. Never read (cold start with switched-off headset + sleeping mouse dongle): percent=-1; absent BT ignored.
    {
        BridgeState state;
        DevicePollSnapshot p;
        DeviceStatus headset;
        headset.key = L"steelseries:2269";
        headset.name = L"SteelSeries Arctis Nova 3P Wireless";
        headset.kind = DeviceKind::Headset;
        headset.via = L"2.4 GHz receiver";
        headset.vid = kArctis.first;
        headset.pid = kArctis.second;
        headset.connected = false;
        headset.percent = -1;
        p.devices.push_back(headset);

        DeviceStatus btAbsent;
        btAbsent.key = L"bt:absent";
        btAbsent.name = L"Absent BT Buds";
        btAbsent.kind = DeviceKind::Headset;
        btAbsent.via = L"Bluetooth";
        btAbsent.btContainer = L"{00000001-0000-0000-0000-000000000001}";
        btAbsent.connected = false;
        btAbsent.percent = -1;
        p.devices.push_back(btAbsent);

        const auto silent = { makeSilent(kPulsar, L"8K Dongle Gen.2", DeviceKind::Mouse) };
        const auto r = state.Step(p, silent, { kArctis, kPulsar }, 1000, kPoll);
        if (r.size() != 2) return fail("3a: expected 2 silent USB receivers and no absent BT device");
        for (const auto& d : r) {
            if (d.percent != -1 || d.charging) return fail("3b: never-read device must have percent=-1, charging=false");
            if (d.key == L"bt:absent") return fail("3c: absent BT device must not be emitted");
        }
    }

    // 4. Unplugged during graceSec: removed immediately.
    {
        BridgeState state;
        DevicePollSnapshot p1;
        DeviceStatus mouse;
        mouse.key = L"kysona:3710:5406";
        mouse.name = L"Pulsar X2 CrazyLight Mini";
        mouse.kind = DeviceKind::Mouse;
        mouse.via = L"2.4 GHz receiver";
        mouse.vid = kPulsar.first;
        mouse.pid = kPulsar.second;
        mouse.connected = true;
        mouse.percent = 55;
        mouse.graceSec = 1800;
        p1.devices.push_back(mouse);
        const auto r1 = state.Step(p1, {}, { kPulsar }, 1000, kPoll);
        if (r1.size() != 1) return fail("4a: expected initial mouse");

        DevicePollSnapshot p2;  // receiver unplugged -> presentUsb empty
        const auto r2 = state.Step(p2, {}, {}, 61000, kPoll);
        if (!r2.empty()) return fail("4b: unplugged receiver must be removed immediately");
    }

    // 5. ROG Omni receiver with active mouse (push_back without vid/pid) + cable/dongle dedup: single entry, no ghost.
    {
        std::set<ProductId> claimedBefore, claimedAfter{ kRogOmni };
        std::vector<DeviceStatus> out;
        DeviceStatus rogMouse;
        rogMouse.key = L"rog:1994";
        rogMouse.name = L"ROG Harpe Ace";
        rogMouse.kind = DeviceKind::Mouse;
        rogMouse.via = L"ROG receiver";
        rogMouse.connected = true;
        rogMouse.percent = 80;
        // Intentionally vid=0, pid=0 (just like rog.cpp ctx.out.push_back(s) + ctx.Claim(0x0B05, 0x1ACE))
        out.push_back(rogMouse);

        std::set<ProductId> unrep;
        RecordDriverClaims(claimedBefore, claimedAfter, out, 0, unrep);
        std::map<ProductId, ProductInfo> usb{
            { kRogOmni, ProductInfo{ kRogOmni.first, kRogOmni.second, L"ROG OMNI RECEIVER", DeviceKind::Mouse } },
            { kAtkDongle, ProductInfo{ kAtkDongle.first, kAtkDongle.second, L"ATK Dongle", DeviceKind::Other } },
        };
        if (!BuildSilentReceivers(unrep, out, usb).empty()) return fail("5a: ROG Omni must not produce a ghost receiver");

        // Cable + paired receiver claimed in the same driver call (even with different kind/via).
        const auto claimedBefore2 = claimedAfter;
        auto claimedAfter2 = claimedAfter;
        claimedAfter2.insert(kAtkCable);
        claimedAfter2.insert(kAtkDongle);
        const size_t outBefore2 = out.size();
        DeviceStatus atkCable;
        atkCable.key = L"atk:1001";
        atkCable.name = L"ATK Keyboard";
        atkCable.kind = DeviceKind::Keyboard;
        atkCable.via = L"USB cable";
        atkCable.vid = kAtkCable.first;
        atkCable.pid = kAtkCable.second;
        atkCable.connected = true;
        atkCable.percent = 90;
        out.push_back(atkCable);
        RecordDriverClaims(claimedBefore2, claimedAfter2, out, outBefore2, unrep);
        if (!BuildSilentReceivers(unrep, out, usb).empty()) return fail("5b: cable+dongle claim must not produce a ghost receiver");
    }

    // 6. Missed reply triggers second poll: silentReceivers are separate from snapshot.devices.
    {
        DevicePollSnapshot first;  // 0 driver devices (mouse missed a query), while lastDriverCount was 1
        if (!ShouldRetry(first, 1)) return fail("6a: missed reply must trigger retry");
        DeviceStatus mouse;
        mouse.key = L"kysona:3710:5406";
        mouse.connected = true;
        mouse.percent = 55;
        first.devices.push_back(mouse);
        if (ShouldRetry(first, 1)) return fail("6b: complete reply must not trigger retry");
    }

    return 0;
}
