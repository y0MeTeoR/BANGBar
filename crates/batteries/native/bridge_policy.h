#pragma once
// Pure decision logic for Bar's BatteryHub bridge: no Win32 or HID calls, so it can be unit-tested
// directly without hardware.
#include "battery_state.h"
#include "devices.h"

#include <cstdint>
#include <cwctype>
#include <map>
#include <set>
#include <string>
#include <utility>
#include <vector>

namespace bridge_policy {

using ProductId = std::pair<std::uint16_t, std::uint16_t>;

struct Entry {
    DeviceStatus st;
    battery_state::Reading reading;
    std::uint64_t seen = 0;
};

struct ProductInfo {
    std::uint16_t vid = 0;
    std::uint16_t pid = 0;
    std::wstring name;
    DeviceKind kind = DeviceKind::Other;
};

struct EmittedDevice {
    std::wstring key;
    std::wstring name;
    int kind = 0;
    int percent = -1;
    bool charging = false;
    std::wstring container;
};

inline std::wstring Lower(std::wstring s) {
    for (auto& ch : s) ch = static_cast<wchar_t>(towlower(ch));
    return s;
}

inline std::wstring Hex4(std::uint16_t v) {
    static const wchar_t kDigits[] = L"0123456789ABCDEF";
    std::wstring s(4, L'0');
    s[0] = kDigits[(v >> 12) & 0xF];
    s[1] = kDigits[(v >> 8) & 0xF];
    s[2] = kDigits[(v >> 4) & 0xF];
    s[3] = kDigits[v & 0xF];
    return s;
}

inline bool IsBluetoothHidPath(const std::wstring& path) {
    const std::wstring p = Lower(path);
    return p.find(L"{00001124-0000-1000-8000-00805f9b34fb}") != std::wstring::npos ||
           p.find(L"{00001812-0000-1000-8000-00805f9b34fb}") != std::wstring::npos;
}

inline bool IsBluetoothVia(const std::wstring& via) {
    const std::wstring v = Lower(via);
    return v.find(L"bluetooth") != std::wstring::npos || v.find(L"phone") != std::wstring::npos;
}

inline bool IsHexChar(wchar_t c) {
    return (c >= L'0' && c <= L'9') || (c >= L'a' && c <= L'f') || (c >= L'A' && c <= L'F');
}

inline bool ContainsHex4(const std::wstring& key, std::uint16_t pid) {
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

// Called right after a single driver poll. A product newly claimed during a call that also pushed an
// entry without vid/pid (e.g. ROG Omni, NZXT, Corsair Bragi) or any entry for the same vendor (e.g.
// cable + paired receiver deduplication in Bloody, Dareu, Darmoshark, TurtleBeach, Audeze, ATK,
// Fnatic/Eweadn) is treated as already represented so we never emit a ghost receiver beside it.
inline void RecordDriverClaims(
    const std::set<ProductId>& claimedBefore,
    const std::set<ProductId>& claimedAfter,
    const std::vector<DeviceStatus>& out,
    size_t outBefore,
    std::set<ProductId>& unrepresentedClaims) {
    bool addedUnattributed = false;
    std::set<std::uint16_t> addedVids;
    for (size_t i = outBefore; i < out.size(); ++i) {
        if (out[i].vid == 0 || out[i].pid == 0) addedUnattributed = true;
        if (out[i].vid != 0) addedVids.insert(out[i].vid);
    }
    for (const auto& vp : claimedAfter) {
        if (claimedBefore.count(vp)) continue;
        if (addedUnattributed || addedVids.count(vp.first)) continue;
        unrepresentedClaims.insert(vp);
    }
}

// Builds disconnected placeholders for plugged-in USB receivers that a driver claimed without
// pushing any representing entry.
inline std::vector<DeviceStatus> BuildSilentReceivers(
    const std::set<ProductId>& unrepresentedClaims,
    const std::vector<DeviceStatus>& driverOut,
    const std::map<ProductId, ProductInfo>& presentUsb) {
    std::vector<DeviceStatus> out;
    for (const auto& vp : unrepresentedClaims) {
        auto infoIt = presentUsb.find(vp);
        if (infoIt == presentUsb.end() || infoIt->second.name.empty()) continue;
        bool represented = false;
        for (const auto& s : driverOut) {
            if ((s.vid == vp.first && s.pid == vp.second) ||
                ((s.vid == 0 || s.vid == vp.first) && ContainsHex4(s.key, vp.second))) {
                represented = true;
                break;
            }
        }
        if (represented) continue;
        DeviceStatus s;
        s.key = L"receiver:" + Hex4(vp.first) + L":" + Hex4(vp.second);
        s.name = infoIt->second.name;
        s.kind = infoIt->second.kind;
        s.via = L"2.4 GHz receiver";
        s.vid = vp.first;
        s.pid = vp.second;
        s.connected = false;
        s.percent = -1;
        out.push_back(std::move(s));
    }
    return out;
}

// Retry check runs strictly on real driver entries, never on synthesized receiver placeholders.
inline bool ShouldRetry(const DevicePollSnapshot& first, size_t lastDriverCount) {
    if (first.devices.size() < lastDriverCount) return true;
    for (const auto& s : first.devices)
        if (!s.rawReportPolicy && !s.retryAfterMs && !s.unsupported && s.connected && !s.asleep && s.percent < 0 && s.levelText.empty())
            return true;
    return false;
}

struct BridgeState {
    std::map<std::wstring, Entry> entries;
    battery_state::ChargeSmoother smoother;

    std::vector<EmittedDevice> Step(
        DevicePollSnapshot& poll,
        const std::vector<DeviceStatus>& silentReceivers,
        const std::set<ProductId>& presentUsb,
        std::uint64_t now,
        std::uint64_t pollMs) {
        using namespace battery_state;
        std::set<std::wstring> here, names;
        for (auto& s : poll.devices) {
            // Not settled yet: the next look has it.
            if (s.retryAfterMs) continue;
            smoother.Apply(s, now);
            Entry& e = entries[s.key];
            // A reading from before the second look still counts as one.
            auto prior = poll.priorReports.find(s.cacheIdentity);
            if (prior != poll.priorReports.end()) Observe(e.reading, prior->second, now);
            Observe(e.reading, s, now);
            here.insert(s.key);
            if (s.connected && s.percent >= 0) names.insert(s.name);
            e.st = s;
            e.seen = now;
        }
        for (auto it = entries.begin(); it != entries.end();) {
            Entry& e = it->second;
            if (!here.count(it->first)) {
                auto what = Missing(e.st, e.reading, poll, e.seen, now, pollMs, names.count(e.st.name) != 0);
                if (what == MissingAction::Remove || what == MissingAction::Invalidate) {
                    it = entries.erase(it);
                    continue;
                }
                if (what == MissingAction::KeepGrace) {
                    if (e.st.vid && e.st.pid && !presentUsb.count({ e.st.vid, e.st.pid })) {
                        it = entries.erase(it);
                        continue;
                    }
                    // Keep the last level during the driver's grace period, without reporting charging.
                    e.st.asleep = true;
                    e.st.charging = false;
                    e.st.full = false;
                } else if (what == MissingAction::KeepBound) {
                    MarkMissing(e.st, MissingOutcome(e.reading, poll));
                }
            }
            ++it;
        }

        std::vector<EmittedDevice> out;
        std::set<ProductId> emittedProducts;
        std::set<std::wstring> emittedNames;
        for (const auto& [key, e] : entries) {
            const View v = Resolve(e.st, e.reading, now, pollMs, true);
            int percent = -1;
            bool charging = false;
            if (v.state == State::Disconnected) {
                const bool usbReceiver = e.st.btContainer.empty() && !IsBluetoothVia(e.st.via) &&
                                         e.st.vid && e.st.pid && presentUsb.count({ e.st.vid, e.st.pid });
                if (!usbReceiver || names.count(e.st.name)) continue;
                percent = -1;
                charging = false;
            } else if (v.state == State::Current) {
                percent = v.percent;
                charging = v.charging && !v.full;
            } else if (v.state == State::LastKnown) {
                percent = v.percent;
                charging = false;
            } else {
                percent = -1;
                charging = false;
            }
            if (e.st.vid && e.st.pid) emittedProducts.insert({ e.st.vid, e.st.pid });
            if (!e.st.name.empty()) emittedNames.insert(e.st.name);
            out.push_back(EmittedDevice{ key, e.st.name, static_cast<int>(e.st.kind), percent, charging, e.st.btContainer });
        }
        for (const auto& s : silentReceivers) {
            if (s.vid && s.pid && emittedProducts.count({ s.vid, s.pid })) continue;
            if (!s.name.empty() && emittedNames.count(s.name)) continue;
            out.push_back(EmittedDevice{ s.key, s.name, static_cast<int>(s.kind), -1, false, L"" });
        }
        return out;
    }
};

}  // namespace bridge_policy
