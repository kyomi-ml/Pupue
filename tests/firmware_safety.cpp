// The production sketch runs against memory-only USB, mouse and clock stubs.
#include <cassert>
#include <chrono>
#include <cstddef>
#include <cstdlib>
#include <stdint.h>
#include <cstring>
#include <iostream>
#include <thread>

#ifdef _MSC_VER
#define __attribute__(args)
#endif

static uint32_t clockMs = 0;
static uint8_t MCUSR = 0;
constexpr uint8_t WDRF = 3;
constexpr uint8_t PORF = 0, EXTRF = 1, BORF = 2;
constexpr int A0 = 0;
constexpr int A1 = 1;
#define _BV(bit) (1 << (bit))
#define PUPUE_BOARD_ID 1
uint32_t millis() { return clockMs; }
uint32_t micros() { return 1000 * clockMs; }
void delay(uint32_t duration) { clockMs += duration; }
int analogRead(int pin) { return pin + 1; }

struct USBHID {};
struct USBReadParser {
    virtual void Parse(uint16_t, const uint8_t*, const uint16_t&) = 0;
};
static struct {
    bool suspended = false;
    bool isSuspended() { return suspended; }
} USBDevice;
struct HIDReportParser {
    virtual void Parse(USBHID*, bool, uint8_t, uint8_t*) = 0;
};
constexpr uint8_t USB_STATE_MASK = 0xF0;
constexpr uint8_t USB_STATE_RUNNING = 0x90;
constexpr uint8_t USB_DETACHED_SUBSTATE_INITIALIZE = 0x11;
constexpr uint8_t USB_DETACHED_SUBSTATE_ILLEGAL = 0x13;
constexpr uint8_t USB_STATE_ERROR = 0xA0;
constexpr uint8_t hrNAK = 4;
static void pollHid();
struct USB {
    uint8_t state = 0;
    HIDReportParser *parser = nullptr;
    uint8_t *pending = nullptr;
    uint8_t length = 0;
    int initResult = 0;
    int Init() { return initResult; }
    void setUsbTaskState(uint8_t next) { state = next; }
    void Task() {
        pollHid();
        if (pending) {
            assert(parser && state == USB_STATE_RUNNING);
            parser->Parse(nullptr, false, length, pending);
            pending = nullptr;
        }
    }
    uint8_t getUsbTaskState() { return state; }
};
struct HIDUniversal {
protected:
    uint16_t VID = 0x1234, PID = 0x5678;
    uint8_t pollInterval = 2;
    uint32_t qNextPollTime = 0;
    USB *host;
public:
    bool ready = false;
    uint8_t pollResult = hrNAK;
    bool firstInterfaceReports = false;
    uint8_t bNumIface = 1;
    struct { uint8_t bmInterface = 0; } hidInterfaces[1];
    const uint8_t *descriptor = nullptr;
    uint16_t descriptorSize = 0;
    uint8_t descriptorStatus = 0;
    int descriptorReads = 0;
    virtual uint8_t OnInitSuccessful() { return 0; }
    uint8_t GetReportDescr(uint16_t index, USBReadParser *parser) {
        assert(index == hidInterfaces[0].bmInterface);
        ++descriptorReads;
        if (descriptor) parser->Parse(descriptorSize, descriptor, 0);
        return descriptorStatus;
    }
    void startPollingNow() { qNextPollTime = clockMs; }
    explicit HIDUniversal(USB *usb) : host(usb) {}
    bool isReady() { return ready; }
    virtual uint8_t Release() { ready = false; qNextPollTime = 0; return 0; }
    virtual uint8_t Poll() {
        if (!ready || (int32_t)(clockMs - qNextPollTime) < 0) return 0;
        qNextPollTime = clockMs + pollInterval;
        if (firstInterfaceReports) {
            uint8_t sample[] = {0, 0, 0, 0};
            host->parser->Parse(nullptr, false, sizeof(sample), sample);
        }
        return pollResult;
    }
    void SetReportParser(uint8_t, HIDReportParser *parser) { host->parser = parser; }
};

constexpr uint8_t MOUSE_LEFT = 1, MOUSE_RIGHT = 2, MOUSE_MIDDLE = 4;
constexpr uint8_t MOUSE_PREV = 8, MOUSE_NEXT = 16;
static struct {
    uint8_t buttons = 0;
    int32_t x = 0, y = 0, wheel = 0;
    void begin() {}
    unsigned presses = 0;
    void move(int8_t dx, int8_t dy, int8_t dz) {
        assert(!USBDevice.suspended && dx >= -127 && dy >= -127 && dz >= -127);
        x += dx; y += dy; wheel += dz;
    }
    void press(uint8_t mask) { assert(!USBDevice.suspended); ++presses; buttons |= mask; }
    void release(uint8_t mask) { buttons &= ~mask; }
    void releaseAll() { buttons = 0; }
} Mouse;
static struct {
    uint8_t lastReport[64] = {};
    int incoming = 0;
    void begin(uint8_t*, size_t) {}
    int available() { return incoming; }
    int read() {
        if (!incoming) return -1;
        --incoming;
        return 0;
    }
    void write(const uint8_t *report, size_t length) {
        assert(length <= sizeof(lastReport));
        std::memcpy(lastReport, report, length);
    }
} RawHID;

struct PowerLost {};
static struct {
    uint8_t bytes[128] = {};
    int writesLeft = -1;
    int writes = 0;
    bool readOnly = false;
    template <class T> void get(int address, T &data) {
        assert(address + sizeof(data) <= sizeof(bytes));
        std::memcpy(&data, bytes + address, sizeof(data));
    }
    uint8_t read(int address) { return bytes[address]; }
    void update(int address, uint8_t value) {
        assert(address >= 0 && address < (int)sizeof(bytes));
        if (readOnly || bytes[address] == value) return;
        if (writesLeft == 0) throw PowerLost{};
        if (writesLeft > 0) --writesLeft;
        bytes[address] = value;
        ++writes;
    }
} EEPROM;

#include "../firmware/src/main.cpp"
#include "../firmware/src/hidmouserptparser.cpp"
static void pollHid() { Hid.Poll(); }

static void checkBoardRegistration() {
    std::memset(EEPROM.bytes, 0xFF, sizeof(EEPROM.bytes));
    assert(!readBoardId());
    const uint8_t expected[boardIdSize] = {1, 2, 3, 4, 5, 6, 7, 8, 9};
    const uint8_t other[boardIdSize] = {99};
    uint8_t before[sizeof(EEPROM.bytes)];
    memcpy(before, EEPROM.bytes, sizeof(before));
    const int writes = EEPROM.writes;
    trgEnabled = true;
    registerBoard(expected);
    assert(EEPROM.writes == writes);
    trgEnabled = false;
    registerBoard(expected);
    const int writesNeeded = EEPROM.writes - writes;
    assert(writesNeeded > 2 && memcmp(boardId, expected, boardIdSize) == 0);
    assert(readBoardId());
    uint8_t ping[64] = {};
    sendPong(ping);
    assert((RawHID.lastReport[18] & 1) && memcmp(RawHID.lastReport + 21, expected, boardIdSize) == 0);
    registerBoard(other);
    assert(EEPROM.writes == writes + writesNeeded && memcmp(boardId, expected, boardIdSize) == 0);
    assert(memcmp(EEPROM.bytes, before, eeBoardAddress) == 0);

    for (int cut = 0; cut < writesNeeded; ++cut) {
        memcpy(EEPROM.bytes, before, sizeof(before));
        assert(!readBoardId());
        EEPROM.writesLeft = cut;
        bool interrupted = false;
        try { registerBoard(expected); }
        catch (const PowerLost &) { interrupted = true; }
        assert(interrupted);
        EEPROM.writesLeft = -1;
        assert(!readBoardId());
        registerBoard(expected);
        assert(readBoardId() && memcmp(boardId, expected, boardIdSize) == 0);
    }
    EEPROM.bytes[eeBoardAddress + 9] ^= 0x10;
    assert(!readBoardId());
    sendPong(ping);
    const uint8_t unregistered[boardIdSize] = {};
    assert(memcmp(RawHID.lastReport + 21, unregistered, boardIdSize) == 0);
}

static void checkSampledStackAndFreshBoard() {
    std::memset(EEPROM.bytes, 0xFF, sizeof(EEPROM.bytes));
    const int writes = EEPROM.writes;
    loadPolicyFromEeprom();
    assert(!eePolicyValid && !eePolicySource && !eePolicyGeneration);
    assert(!readBoardId() && EEPROM.writes == writes);
    sendSelfTestFrame();
    assert(!(RawHID.lastReport[8] & 0x02));

    // Synthetic AVR addresses exercise the exact production calculation.
    // The tightest heap gap and the deepest stack occur at different times.
    observeRam(0x600, 0xA00, 0xAFF);
    assert(minFreeRam == 0x400 && peakStackBytes == 0xFF);
    observeRam(0x600, 0x923, 0xAFF);
    assert(minFreeRam == 0x323 && peakStackBytes == 0x1DC);
    observeRam(0x800, 0xA00, 0xAFF);
    assert(minFreeRam == 0x200 && peakStackBytes == 0x1DC);
    observeRam(0xA01, 0xA00, 0xAFF);
    assert(!minFreeRam && peakStackBytes == 0x1DC);
    sendSelfTestFrame();
    assert(RawHID.lastReport[26] == 1 && readLe16(RawHID.lastReport + 27) == 0x1DC);
    assert(EEPROM.writes == writes);
}

static void checkEepromRecovery() {
    std::memset(EEPROM.bytes, 0xFF, sizeof(EEPROM.bytes));
    uint8_t legacy[eeLegacySize] = {};
    legacy[0] = EE_MAGIC;
    legacy[1] = eeLegacyVersion;
    legacy[6] = 4;
    legacy[7] = 0x01;
    writeLe16(legacy + 8, 150);
    writeLe16(legacy + 13, 410);
    writeLe16(legacy + 16, eeCrc16(legacy, 16));
    std::memcpy(EEPROM.bytes, legacy, sizeof(legacy));
    loadPolicyFromEeprom();
    assert(eePolicyValid && eePolicySource == 1 && trgTtlMs == 410);
    sendSelfTestFrame();
    assert(RawHID.lastReport[8] & 0x02);

    trgTtlMs = 500;
    savePolicyToEeprom();
    assert(eePolicySource == eeSlotA && eePolicyGeneration == 1);
    trgTtlMs = 600;
    savePolicyToEeprom();
    assert(eePolicySource == eeSlotB && eePolicyGeneration == 2);
    const int writes = EEPROM.writes;
    savePolicyToEeprom();
    assert(EEPROM.writes == writes);
    sendSelfTestFrame();
    assert(readLe16(RawHID.lastReport + 36) == 2);
    EEPROM.readOnly = true;
    trgTtlMs = 700;
    savePolicyToEeprom();
    EEPROM.readOnly = false;
    sendSelfTestFrame();
    assert((RawHID.lastReport[30] & 2) && readLe16(RawHID.lastReport + 36) == 2);
    eepromFault = false;
    assert(std::memcmp(EEPROM.bytes, legacy, sizeof(legacy)) == 0);

    uint8_t previous[sizeof(EEPROM.bytes)];
    std::memcpy(previous, EEPROM.bytes, sizeof(previous));
    trgTtlMs = 700;
    savePolicyToEeprom();
    const int writesNeeded = EEPROM.writes - writes;
    assert(writesNeeded > 2 && eePolicySource == eeSlotA && eePolicyGeneration == 3);

    // Drop power before every physical byte write, including the final marker.
    for (int cut = 0; cut < writesNeeded; ++cut) {
        std::memcpy(EEPROM.bytes, previous, sizeof(previous));
        EEPROM.writesLeft = cut;
        trgTtlMs = 700;
        bool interrupted = false;
        try { savePolicyToEeprom(); }
        catch (const PowerLost &) { interrupted = true; }
        assert(interrupted);
        EEPROM.writesLeft = -1;
        trgEnabled = true;
        loadPolicyFromEeprom();
        assert(eePolicyValid && eePolicySource == eeSlotB && eePolicyGeneration == 2);
        assert(trgTtlMs == 600 && !trgEnabled);
    }

    std::memcpy(EEPROM.bytes, previous, sizeof(previous));
    uint8_t *const newest = EEPROM.bytes + eeSlotAddress(eeSlotB);
    newest[13] ^= 0x40; // checksum no longer agrees
    loadPolicyFromEeprom();
    assert(eePolicySource == eeSlotA && eePolicyGeneration == 1 && trgTtlMs == 500);

    std::memcpy(EEPROM.bytes, previous, sizeof(previous));
    writeLe16(newest + 13, 0); // CRC alone does not make the value valid
    writeLe16(newest + 18, eeCrc16(newest, 18));
    loadPolicyFromEeprom();
    assert(eePolicySource == eeSlotA && trgTtlMs == 500);

    std::memcpy(EEPROM.bytes, previous, sizeof(previous));
    uint8_t *const oldest = EEPROM.bytes + eeSlotAddress(eeSlotA);
    writeLe16(oldest + 16, UINT16_MAX - 1);
    writeLe16(oldest + 18, eeCrc16(oldest, 18));
    writeLe16(newest + 16, UINT16_MAX);
    writeLe16(newest + 18, eeCrc16(newest, 18));
    trgTtlMs = 800;
    savePolicyToEeprom();
    loadPolicyFromEeprom();
    assert(eePolicySource == eeSlotA && eePolicyGeneration == 0 && trgTtlMs == 800);

    oldest[eeCommitOffset] = 0;
    newest[eeCommitOffset] = 0;
    loadPolicyFromEeprom();
    assert(eePolicyValid && eePolicySource == 1 && trgTtlMs == 410);
}

static void checkMouseReports() {
    stopTrigger();
    flushMoves();
    Mou.resetLearner();
    uint8_t basic[] = {MOUSE_PREV, 0xF9, 0x18};
    Mou.Parse(nullptr, false, sizeof(basic), basic);
    assert(Mouse.buttons == MOUSE_PREV && pendX == -7 && pendY == 24 && pendZ == 0);
    flushMoves();

    Mou.resetLearner();
    uint8_t boot[] = {MOUSE_RIGHT, 0x85, 0x12, 0xFD};
    Mou.Parse(nullptr, false, sizeof(boot), boot);
    assert(Mouse.buttons == MOUSE_RIGHT && pendX == -123 && pendY == 18 && pendZ == -3);
    flushMoves();
    uint8_t withId[] = {0x13, MOUSE_NEXT, 0x71, 0xFA, 0x03};
    Mou.Parse(nullptr, true, sizeof(withId), withId);
    assert(Mouse.buttons == MOUSE_NEXT && pendX == 113 && pendY == -6 && pendZ == 3);
    assert(Mou.activeLength() == 4 && Mou.lenFirst[4][0] == MOUSE_RIGHT);
    assert(Mou.lenLast[4][0] == MOUSE_NEXT);
    flushMoves();

    // Malformed input must not change the current physical state or learner.
    Mou.Parse(nullptr, false, 4, nullptr);
    Mou.Parse(nullptr, true, 3, basic);
    for (unsigned len = 0; len < 256; ++len)
        if (len < 3 || len >= RPT_MAX_TRACKED_LEN)
            Mou.Parse(nullptr, false, (uint8_t)len, boot);
    assert(Mou.malformedReports == 245 && Mou.droppedReports == 245);
    assert(Mou.trustedMask == (1U << 4) && Mou.lenVotes[4] == 2 && Mou.lastLen == 4);
    assert(Mouse.buttons == MOUSE_NEXT && pendX == 0 && pendY == 0 && pendZ == 0);
    sendStatsFrame();
    assert(RawHID.lastReport[54] == 1 && readLe16(RawHID.lastReport + 61) == 245);
    sendSelfTestFrame();
    const auto &report = RawHID.lastReport;
    assert(report[16] == 1 && report[17] == 1 && readLe16(report + 18) == 0x1234);
    assert(readLe16(report + 20) == 0x5678 && report[22] == 2);
    assert(report[23] == 4 && report[24] == 4 && report[25] == 2);

    Hid.ready = false;
    loop();
    assert(!Mou.trustedMask && !Mou.lenVotes[4] && !Mou.lastLen && !Mouse.buttons);
    assert(Mou.malformedReports == 245 && Mou.droppedReports == 245);
    sendSelfTestFrame();
    assert(report[16] == 1);
    for (int i = 17; i < 26; ++i) assert(!report[i]);
    assert(report[26] == 1 && readLe16(report + 27) == 0x1DC);
    Hid.ready = true;
    loop();

    uint8_t wide[] = {MOUSE_MIDDLE, 0xFE, 0xAB, 0xFE, 0x23, 0x01};
    const int32_t x = Mouse.x, y = Mouse.y, z = Mouse.wheel;
    Mou.Parse(nullptr, false, sizeof(wide), wide);
    assert(Mouse.buttons == MOUSE_MIDDLE && pendX == -341 && pendY == 291 && pendZ == -2);
    flushMoves();
    assert(Mouse.x - x == -341 && Mouse.y - y == 291 && Mouse.wheel - z == -2);
    Mou.Parse(nullptr, false, sizeof(wide), wide);
    assert(Mou.activeLength() == 6);
    sendSelfTestFrame();
    assert(report[23] == 6 && report[25] == 3);
    Mou.setPinnedLen(4);
    Mou.setPinnedLen(2);
    Mou.setPinnedLen(99);
    Usb.state = 0;
    loop();
    assert(Mou.pinnedLen == 4 && Mou.trustedMask == (1U << 4) && !Mou.lenVotes[6]);
    assert(!pendX && !pendY && !pendZ && !Mouse.buttons);
    Usb.state = USB_STATE_RUNNING;
    loop();
    Mou.Parse(nullptr, false, sizeof(wide), wide);
    assert(!Mouse.buttons && !pendX && !pendY && !pendZ);
    Mou.Parse(nullptr, false, sizeof(boot), boot);
    assert(Mouse.buttons == MOUSE_RIGHT && pendX == -123 && pendY == 18 && pendZ == -3);
    flushMoves();
    onButtonMask(0);
    Mou.resetLearner();
    clockMs += RPT_BOOTSTRAP_MS + 1;
    Mou.Parse(nullptr, false, sizeof(boot), boot);
    assert(!Mouse.buttons && !pendX && !Mou.activeLength());
    clockMs += RPT_TRUST_GAP_MS + 1;
    Mou.Parse(nullptr, false, sizeof(boot), boot);
    assert(!Mouse.buttons && !pendX && !Mou.activeLength());
    Mou.resetLearner();
}

static void checkHostExpiry() {
    clockMs = UINT32_MAX - 100;
    lastHostMs = lastMoveFlush = clockMs;
    onButtonMask(HS_BTN_LEFT | HS_BTN_MIDDLE);
    trgEnabled = true;
    clockMs += HOST_TIMEOUT_MS;
    failSafeTick();
    assert(trgEnabled);
    ++clockMs;
    hostX = 12;
    hostY = -7;
    loop();
    assert(hostTimeouts == 1 && !trgEnabled && !hostX && !hostY);
    assert(Mouse.buttons == (MOUSE_LEFT | MOUSE_MIDDLE));
    loop();
    assert(hostTimeouts == 1);
    sendStatsFrame();
    assert(RawHID.lastReport[63] == 1);

    uint8_t ping[64] = {CMD_PING};
    ping[4] = PUBLIC_TAG & 255;
    ping[5] = (PUBLIC_TAG >> 8) & 255;
    ping[6] = (PUBLIC_TAG >> 16) & 255;
    std::memcpy(ping + 8, sessionNonce, 4);
    lastHostMs = clockMs;
    trgEnabled = clickPending = true;
    ++clockMs;
    processPacket(ping);
    assert(clickPending && trgEnabled && lastHostMs == clockMs - 1);
    ping[8] ^= 0x80;
    std::memcpy(rawhidData, ping, sizeof(ping));
    RawHID.incoming = 65;
    loop();
    assert(!RawHID.incoming && !trgEnabled && !clickPending && !seqSeen);
    assert(sessionNonce[0] == ping[8] && Mouse.buttons == (MOUSE_LEFT | MOUSE_MIDDLE));
    rawhidData[8] ^= 1;
    RawHID.incoming = 9;
    loop();
    assert(!RawHID.incoming && sessionNonce[0] == ping[8]);
    onButtonMask(HS_BTN_MIDDLE);
    trgEnabled = true;
    botPress();
    clickHolding = true;
    clockMs += HOST_TIMEOUT_MS + 1;
    loop();
    assert(!trgEnabled && !botLmb && !clickHolding && Mouse.buttons == MOUSE_MIDDLE);
    onButtonMask(0);
}

static void checkSaturation() {
    Mou.resetLearner();
    uint8_t zero[] = {0, 0, 0};
    for (uint32_t i = 0; i < 70000UL; ++i) {
        Mou.Parse(nullptr, false, 3, zero);
        Mou.Parse(nullptr, false, 2, zero);
        ++clockMs;
    }
    assert(Mou.malformedReports == UINT16_MAX && Mou.lenVotes[3] == UINT16_MAX);
    assert(Mou.activeLength() == 3 && Mou.totalReports == (uint16_t)140000UL);
    assert(Mou.droppedReports == (uint16_t)70000UL);
    sendSelfTestFrame();
    assert(RawHID.lastReport[25] == 1);
    for (int i = 0; i < 260; ++i) {
        trgEnabled = true;
        failSafeTick();
    }
    assert(!trgEnabled && hostTimeouts == UINT8_MAX);
    sendStatsFrame();
    assert(readLe16(RawHID.lastReport + 61) == UINT16_MAX && RawHID.lastReport[63] == UINT8_MAX);
}

static void checkJournal() {
    std::memset(EEPROM.bytes, 0xFF, sizeof(EEPROM.bytes));
    readJournal();
    assert(!journalCount && !journalSequence);
    journalSequence = UINT16_MAX - 5;
    for (int i = 0; i < 10; ++i) {
        journalWritten = 0;
        logFault(WATCHDOG_RESET);
    }
    readJournal();
    assert(journalCount == 8 && journalSequence == 4);
    uint8_t before[sizeof(EEPROM.bytes)];
    memcpy(before, EEPROM.bytes, sizeof(before));
    const int writes = EEPROM.writes;
    logFault(LOW_VOLTAGE);
    const int needed = EEPROM.writes - writes;
    logFault(LOW_VOLTAGE);
    assert(needed >= 3 && EEPROM.writes == writes + needed);
    for (int cut = 0; cut < needed; ++cut) {
        memcpy(EEPROM.bytes, before, sizeof(before));
        readJournal();
        journalWritten = 0;
        EEPROM.writesLeft = cut;
        try { logFault(LOW_VOLTAGE); assert(false); }
        catch (const PowerLost &) {}
        EEPROM.writesLeft = -1;
        readJournal();
        assert(journalSequence == 4 && journalCount >= 7);
        assert(!memcmp(before, EEPROM.bytes, 86));
    }
    journalWritten = 0;
    logFault(LOW_VOLTAGE);
    readJournal();
    sendSelfTestFrame();
    const auto &out = RawHID.lastReport;
    assert(out[29] == 1 && readLe16(out + 34) == 5 && out[38] == 8);
    assert(out[39] == LOW_VOLTAGE && out[40] == WATCHDOG_RESET);
    EEPROM.bytes[journalAddress(5) + 3] ^= 1;
    readJournal();
    assert(journalCount == 7 && journalSequence == 4);
}

static void checkStandaloneRecovery() {
    bootGuard = 0;
    bootResetFlags = _BV(PORF);
    beginBootHealth();
    assert(!safeBoot && !crashStreak);
    for (int i = 1; i <= 3; ++i) {
        bootResetFlags = (i == 2) ? 0 : _BV(WDRF);
        journalWritten = 0;
        beginBootHealth();
        assert(crashStreak == i && safeBoot == (i == 3));
    }
    journalWritten = 0;
    const int writes = EEPROM.writes;
    beginBootHealth();
    assert(safeBoot && EEPROM.writes == writes);
    clockMs = UINT32_MAX - 3000;
    Usb.state = USB_STATE_ERROR;
    Usb.initResult = -1;
    onButtonMask(HS_BTN_LEFT);
    loop();
    assert(!Mouse.buttons && !mouseConnected() && hostRecovering);
    clockMs += 4999;
    loop();
    assert(!hostRetries);
    ++clockMs;
    loop();
    assert(hostRetries == 1 && !usbHostReady);
    const int afterFault = EEPROM.writes;
    for (int i = 0; i < 4; ++i) {
        clockMs += 5000;
        loop();
    }
    assert(hostRetries == 5 && EEPROM.writes == afterFault);
    Usb.initResult = 0;
    clockMs += 5000;
    loop();
    loop();
    assert(hostRetries == 6 && usbHostReady && !hostRecovering);
    clockMs += 60000; // no mouse, no PC application
    loop();
    assert(!bootGuard && safeBoot && hostRetries == 6);
    sendSelfTestFrame();
    const auto &out = RawHID.lastReport;
    assert(out[30] == 1 && out[31] == 3 && readLe16(out + 32) == 6);
    assert(out[39] == HOST_RESTARTED && out[40] == INIT_FAILED && out[41] == HOST_ERROR);
    Usb.state = USB_STATE_RUNNING;
    Hid.ready = true;
    loop();
    uint8_t sample[] = {MOUSE_LEFT | MOUSE_NEXT, 5, 0xFE, 1};
    const int32_t x = Mouse.x, y = Mouse.y, z = Mouse.wheel;
    const auto rapid = rapidEdges, held = longHolds;
    Usb.length = sizeof(sample);
    Usb.pending = sample;
    ++clockMs;
    loop();
    flushMoves();
    assert(Mouse.buttons == sample[0] && Mouse.x == x + 5 && Mouse.y == y - 2 && Mouse.wheel == z + 1);
    clockMs += 5;
    onButtonMask(MOUSE_LEFT);
    assert(Mouse.buttons == MOUSE_LEFT);
    clockMs += 1995;
    onButtonMask(0);
    sendSelfTestFrame();
    assert(!Mouse.buttons && !trgEnabled && !clickPending);
    assert(readLe16(out + 47) == rapid + 1 && readLe16(out + 49) == held + 1);
    beginBootHealth();
    assert(!safeBoot && crashStreak == 1);
    bootResetFlags = _BV(PORF);
    beginBootHealth();
    assert(!safeBoot && !crashStreak);
}

static void checkBootstrapRelease() {
    Mou.resetLearner(true);
    uint8_t down[] = {MOUSE_LEFT | MOUSE_NEXT, 0, 0, 0};
    uint8_t wrong[] = {0, 1, 1};
    uint8_t up[] = {MOUSE_RIGHT | MOUSE_NEXT, 12, 12, 12};
    const int32_t x = Mouse.x, y = Mouse.y, z = Mouse.wheel;
    Mou.Parse(nullptr, false, sizeof(down), down);
    assert(Mouse.buttons == down[0]);
    clockMs += 300;
    Mou.Parse(nullptr, false, sizeof(wrong), wrong);
    assert(Mouse.buttons == down[0]);
    Mou.Parse(nullptr, false, sizeof(up), up);
    assert(Mouse.buttons == MOUSE_NEXT && !Mou.trustedMask);
    clockMs += 300;
    up[0] = 0;
    Mou.Parse(nullptr, false, sizeof(up), up);
    flushMoves();
    assert(!Mouse.buttons && !physButtons && !Mou.trustedMask);
    assert(x == Mouse.x && y == Mouse.y && z == Mouse.wheel);
    Mou.resetLearner();
    down[0] = MOUSE_LEFT;
    Mou.Parse(nullptr, false, sizeof(down), down);
    clockMs += 300;
    Mou.Parse(nullptr, false, sizeof(up), up);
    assert(!Mouse.buttons && !physButtons && !Mou.trustedMask);
}

static void checkPollRecovery() {
    const auto retries = hostRetries;
    const auto events = mouseDisconnects;
    const int writes = EEPROM.writes;
    assert(mouseConnected());
    clockMs = UINT32_MAX - 10000;
    Hid.startPollingNow();
    const uint16_t errors = Hid.pollErrors;
    onButtonMask(HS_BTN_LEFT | HS_BTN_MIDDLE);
    for (unsigned i = 0; i < 6000; ++i) { loop(); ++clockMs; }
    assert(Hid.pollErrors == errors);
    assert(mouseConnected() && !hostRecovering && hostRetries == retries);
    assert(Mouse.buttons == (MOUSE_LEFT | MOUSE_MIDDLE));
    Hid.pollResult = 5; // hrSTALL
    for (unsigned i = 0; i < 498; ++i) { loop(); ++clockMs; }
    Hid.pollResult = hrNAK;
    loop();
    assert(Hid.pollErrors == errors + 249 && Hid.lastError == 5);
    sendSelfTestFrame();
    assert(RawHID.lastReport[53] == 5 && readLe16(RawHID.lastReport + 54) == errors + 249);
    assert(mouseConnected() && mouseDisconnects == events && Mouse.buttons);
    onButtonMask(0);
    Hid.pollResult = 5;
    Hid.firstInterfaceReports = true; // working pointer plus faulty second interface
    Mou.startBootstrap();
    for (unsigned i = 0; i < 3000; ++i) { ++clockMs; loop(); }
    assert(Hid.pollErrors == errors + 249);
    assert(mouseConnected() && mouseDisconnects == events && hostRetries == retries);
    Hid.firstInterfaceReports = false;
    onButtonMask(HS_BTN_RIGHT);
    Hid.startPollingNow();
    for (unsigned i = 0; i < 500; ++i) { loop(); ++clockMs; }
    assert(Mouse.buttons == MOUSE_RIGHT && mouseConnected());
    loop();
    assert(!mouseConnected() && !Mouse.buttons && hostRecovering);
    assert(mouseDisconnects == events + 1 && hostRetries == retries);
    assert(EEPROM.writes == writes);
    Hid.pollResult = 0;
    clockMs += 2;
    loop();
    assert(mouseConnected() && !hostRecovering && hostRetries == retries);
    Hid.pollResult = 5;
    Hid.startPollingNow();
    for (unsigned i = 0; i < 5500; ++i) { loop(); ++clockMs; }
    assert(!mouseConnected() && hostRecovering && hostRetries == retries);
    loop();
    assert(hostRetries == retries + 1 && !Hid.ready);
    Hid.pollResult = hrNAK;
    Hid.ready = true;
    Usb.state = USB_STATE_RUNNING;
    loop();
    assert(mouseConnected() && !hostRecovering && !Mouse.buttons);
}

static void checkDescriptors() {
    uint8_t standard[] = {
        5,1,9,2,0xA1,1,9,1,0xA1,0,5,9,0x19,1,0x29,3,0x15,0,0x25,1,
        0x95,3,0x75,1,0x81,2,0x95,1,0x75,5,0x81,3,5,1,9,0x30,9,0x31,
        0x15,0x81,0x25,0x7F,0x75,8,0x95,2,0x81,6,0xC0,0xC0
    };
    uint8_t withId[] = {
        5,1,9,2,0xA1,1,0x85,0x34,9,1,0xA1,0,5,9,0x19,1,0x29,5,0x15,0,0x25,1,
        0x95,5,0x75,1,0x81,2,0x95,1,0x75,3,0x81,1,5,1,9,0x30,9,0x31,9,0x38,
        0x15,0x81,0x25,0x7F,0x75,8,0x95,3,0x81,6,0xC0,0xC0
    };
    const uint8_t compact[] = {
        5,1,9,2,0xA1,1,0x85,1,5,9,0x19,1,0x29,8,0x15,0,0x25,1,0x95,8,
        0x75,1,0x81,2,5,1,9,0x30,9,0x31,9,0x38,0x15,0x81,0x25,0x7F,0x75,
        8,0x95,3,0x81,6,0xC0
    };
    MouseDescriptor descriptor;
    for (unsigned i = 0; i < sizeof(withId); ++i) {
        descriptor.Parse(i, withId, 0);
        assert(!descriptor.length && !descriptor.reportId);
    }
    descriptor.Parse(sizeof(compact), compact, 0);
    assert(descriptor.length == 4 && descriptor.reportId == 1 && descriptor.buttonMask == 255);
    descriptor.Parse(sizeof(compact), compact, 64);
    assert(!descriptor.length && !descriptor.reportId);
    for (unsigned i = 0; i < sizeof(standard); ++i) {
        standard[i] ^= 0x80;
        descriptor.Parse(sizeof(standard), standard, 0);
        assert(!descriptor.length);
        standard[i] ^= 0x80;
    }
    Mou.resetLearner();
    Hid.hidInterfaces[0].bmInterface = 2;
    Hid.descriptor = standard;
    Hid.descriptorSize = sizeof(standard);
    Hid.OnInitSuccessful();
    assert(Mou.layoutLength == 3 && !Mou.layoutId && Mou.layoutMask == 7);
    uint8_t padded[] = {0xFA, 1, 0xFF};
    clockMs += 2500; // descriptor works on the very first frame after idle
    Mou.Parse(nullptr, false, sizeof(padded), padded);
    assert(Mouse.buttons == MOUSE_RIGHT && pendX == 1 && pendY == -1);
    resetMouseState();
    Hid.descriptor = withId;
    Hid.descriptorSize = sizeof(withId);
    Hid.OnInitSuccessful();
    assert(Mou.layoutLength == 4 && Mou.layoutId == 0x34 && Mou.layoutMask == 31);
    const auto learning = Mou.learningDrops, pinned = Mou.pinnedDrops, other = Mou.otherDrops;
    uint8_t frame[] = {0x35, MOUSE_NEXT, 0xFD, 2, 1};
    Mou.Parse(nullptr, false, sizeof(frame), frame);
    assert(!Mouse.buttons && !Mou.lenVotes[4]);
    frame[0] = 0x34;
    Mou.Parse(nullptr, false, sizeof(frame) - 1, frame);
    assert(!Mouse.buttons && !pendX);
    Mou.Parse(nullptr, false, sizeof(frame), frame);
    assert(Mouse.buttons == MOUSE_NEXT && pendX == -3 && pendY == 2 && pendZ == 1);
    resetMouseState();
    Mou.setPinnedLen(6);
    Mou.Parse(nullptr, false, sizeof(frame), frame);
    assert(!Mouse.buttons && !pendX && Mou.activeLength() == 6);
    sendSelfTestFrame();
    const auto &out = RawHID.lastReport;
    assert(out[51] == 1 && out[52] == 2 && readLe16(out + 60) == pinned + 1);
    assert(readLe16(out + 58) == other + 2 && readLe16(out + 56) == learning);
    Hid.descriptorStatus = 5; // a read error invalidates even a plausible result
    Hid.OnInitSuccessful();
    assert(!Mou.layoutLength && !Mou.layoutId);
    Hid.descriptorStatus = 0;
    Hid.bNumIface = 2;
    const auto reads = Hid.descriptorReads;
    Hid.OnInitSuccessful();
    assert(Hid.descriptorReads == reads && !Mou.layoutLength);
    Hid.bNumIface = 1;
    Hid.descriptor = nullptr;
    Mou.resetLearner();
    clockMs += 500;
    Mou.Parse(nullptr, false, sizeof(frame), frame);
    sendSelfTestFrame();
    assert(out[52] == 4 && readLe16(out + 56) == learning + 1);
    assert(!Mouse.buttons && !pendZ);
    Mou.resetLearner();
}

static void checkMotionTotals() {
    resetMouseState();
    const int32_t x = Mouse.x, y = Mouse.y, z = Mouse.wheel;
    int32_t dx = 0, dy = 0, dz = 0;
    for (int delta = INT16_MIN; delta <= INT16_MAX; ++delta) {
        const int reverse = -delta - 1;
        onMouseMove((int16_t)delta, (int16_t)reverse);
        dx += delta;
        dy += reverse;
        onScroll((int8_t)delta);
        dz += (int8_t)delta;
        if (delta % 3 == 0) {
            flushMoves();
            assert(Mouse.x - x == dx && Mouse.y - y == dy && Mouse.wheel - z == dz);
        }
    }
    for (int i = 0; i < 600; ++i) { onScroll(-128); dz -= 128; }
    flushMoves();
    assert(Mouse.x - x == dx && Mouse.y - y == dy && Mouse.wheel - z == dz);
    sendSelfTestFrame();
    assert(RawHID.lastReport[63] == UINT8_MAX);
    hostX = 20;
    onMouseMove(32000, -32000);
    onMouseMove(32000, -32000);
    assert(hostX == 20 && pendX == 32000 && pendY == -32000);
    stopTrigger();
    flushMoves();
    assert(Mouse.x - x == dx + 64000 && Mouse.y - y == dy - 64000);
}

static void checkSleepResume() {
    const int writes = EEPROM.writes;
    const int32_t x = Mouse.x, y = Mouse.y, z = Mouse.wheel;
    const auto wakes = wakeCount;
    onButtonMask(MOUSE_RIGHT);
    const auto presses = Mouse.presses;
    onMouseMove(200, 190);
    onScroll(-7);
    hostX = 10;
    trgEnabled = clickPending = diagPending = true;
    Mou.setPinnedLen(4);
    uint8_t sample[] = {MOUSE_LEFT, 5, 6, 2};
    USBDevice.suspended = true;
    RawHID.incoming = 64;
    Usb.pending = sample;
    Usb.length = sizeof(sample);
    loop();
    clockMs += 9000;
    loop();
    assert(!Usb.pending && Mouse.presses == presses && Mou.sleeping);
    USBDevice.suspended = false;
    loop();
    loop();
    assert(!Mou.sleeping && !Mouse.buttons && !RawHID.incoming && Mou.pinnedLen == 4);
    assert(!hostX && !clickPending && !trgEnabled && !diagPending && !pendX && !pendY && !pendZ);
    assert(Mouse.x == x && Mouse.y == y && Mouse.wheel == z && Mouse.presses == presses);
    sendSelfTestFrame();
    assert(RawHID.lastReport[62] == wakes + 1 && EEPROM.writes == writes);
    ++clockMs;
    Usb.pending = sample;
    loop();
    assert(Mouse.x == x + 5 && Mouse.y == y + 6 && Mouse.wheel == z + 2);
    assert(Mouse.buttons == MOUSE_LEFT && Mouse.presses == presses + 1);
    resetMouseState();
    Mou.resetLearner();
}

static void checkMouseOnlyGesture() {
    const int writes = EEPROM.writes;
    const uint8_t chord = MOUSE_PREV | MOUSE_NEXT;
    // Closed startup window remains closed across a timer wrap and replug.
    clockMs = 100;
    Hid.ready = false;
    loop();
    Hid.ready = true;
    loop();
    onButtonMask(chord);
    clockMs += 2100;
    loop();
    assert(!mouseOnly && !safeBoot);
    onButtonMask(0);
    startupEnded = false; // simulate a new power-on window
    clockMs = 300;
    onButtonMask(MOUSE_NEXT);
    clockMs += 1500;
    onButtonMask(chord);
    clockMs += 1999;
    loop();
    assert(!mouseOnly && !safeBoot);
    trgEnabled = clickPending = true;
    hostX = 25;
    const auto presses = Mouse.presses;
    ++clockMs;
    loop();
    assert(mouseOnly && safeBoot && !hostX && !trgEnabled && !clickPending);
    assert(Mouse.buttons == chord && Mouse.presses == presses);
    onButtonMask(0);
    sendSelfTestFrame();
    assert((RawHID.lastReport[30] & 1) && (RawHID.lastReport[52] & 1));
    assert(EEPROM.writes == writes && !Mouse.buttons);
    onButtonMask(MOUSE_RIGHT);
    assert(Mouse.buttons == MOUSE_RIGHT);
    onButtonMask(0);
    mouseOnly = safeBoot = false; // isolate the remaining soak
}

// Keep one firmware instance, its RAM and mock EEPROM alive between faults.
// One tick = 1 simulated ms. Timed runs pace batches against a monotonic clock.
static void soak(double seconds) {
    using Clock = std::chrono::steady_clock;
    const auto start = Clock::now();
    const auto deadline = start + std::chrono::duration<double>(seconds);
    uint32_t samples = 0, failuresInjected = 0, wakes = 0, nextLog = 60000;
    const int writes = EEPROM.writes;
    uint8_t basic[] = {0, 1, 0xFF, 1};
    uint8_t wide[] = {0, 1, 1, 0, 0xFF, 0xFF};
    lastMoveFlush = clockMs = UINT32_MAX - 255;
    Mou.resetLearner();
    const int32_t x = Mouse.x, y = Mouse.y, z = Mouse.wheel;
    do {
        for (int i = 0; i < 10; ++i) {
            const uint8_t length = ((samples / 1000) % 2) ? 6 : 4;
            ++clockMs;
            Usb.pending = length == 4 ? basic : wide;
            Usb.length = length;
            loop();
            ++samples;
            if (samples % 1000 == 0) {
                flushMoves();
                assert(Mou.activeLength() == length);
                assert(Mouse.x - x == (int32_t)samples && y - Mouse.y == (int32_t)samples);
                assert(Mouse.wheel - z == (int32_t)samples);
                if (length == 4) Usb.state = 0;
                else Hid.ready = false;
                onButtonMask(HS_BTN_NEXT);
                trgEnabled = clickPending = true;
                loop();
                ++failuresInjected;
                assert(!mouseConnected() && !Mouse.buttons && !Mou.trustedMask);
                assert(!clickPending && !trgEnabled && EEPROM.writes == writes);
                Hid.ready = true;
                Usb.state = USB_STATE_RUNNING;
                loop();
                assert(mouseConnected() && !Mouse.buttons && !trgEnabled);
                if (failuresInjected % 10 == 0) {
                    USBDevice.suspended = true;
                    Usb.pending = basic;
                    Usb.length = sizeof(basic);
                    loop();
                    assert(!Usb.pending && Mou.sleeping && !Mouse.buttons);
                    USBDevice.suspended = false;
                    loop();
                    assert(!Mou.sleeping && !Mouse.buttons && !trgEnabled && !hostX);
                    ++wakes;
                }
            }
        }
        if (seconds > 0) {
            if (samples >= nextLog) {
                std::cout << "Continuous soak: " << samples << " reports, "
                          << failuresInjected << " reconnects" << std::endl;
                nextLog += 60000;
            }
            std::this_thread::sleep_until(start + std::chrono::milliseconds(samples));
        }
    } while (seconds > 0 ? Clock::now() < deadline : samples < 3000);
    flushMoves();
    assert(!Mou.droppedReports && Mou.totalReports == (uint16_t)samples);
    assert(Mouse.x - x == (int32_t)samples && y - Mouse.y == (int32_t)samples);
    assert(Mouse.wheel - z == (int32_t)samples && EEPROM.writes == writes);
    std::cout << "Continuous soak passed: "
              << std::chrono::duration<double>(Clock::now() - start).count()
              << " s, " << samples << " reports, " << failuresInjected << " reconnects, "
              << wakes << " wakes\n";
}

int main(int argc, char **argv) {
    MCUSR = _BV(WDRF);
    setup();
    assert(bootResetFlags == _BV(WDRF) && MCUSR == 0);
    Usb.state = USB_STATE_RUNNING;
    Hid.ready = true;
    loop();

    onButtonMask(HS_BTN_LEFT | HS_BTN_NEXT);
    clockMs += PHYS_STALE_MS + 1;
    assert(!physFresh());
    assert(userHoldsLmb() && gateHeld());
    botPress();
    botRelease();
    assert(Mouse.buttons == (MOUSE_LEFT | MOUSE_NEXT));
    onButtonMask(0);
    assert(Mouse.buttons == 0);

    trgEnabled = true;
    onButtonMask(HS_BTN_NEXT);
    updateTriggerObservation(true, 50);
    triggerTick();
    assert(clickPending);
    clockMs = clickAtMs;
    onButtonMask(0);
    loop();
    assert(!clickPending && !clickHolding && Mouse.buttons == 0);

    onButtonMask(HS_BTN_NEXT);
    updateTriggerObservation(true, 50);
    triggerTick();
    assert(clickPending);
    clockMs = clickAtMs;
    clickTick();
    assert(clickHolding && (Mouse.buttons & MOUSE_LEFT) != 0);
    onButtonMask(HS_BTN_LEFT | HS_BTN_NEXT);
    updateTriggerObservation(false, 50);
    assert(!clickHolding && !botLmb && (Mouse.buttons & MOUSE_LEFT) != 0);
    onButtonMask(HS_BTN_NEXT);
    assert((Mouse.buttons & MOUSE_LEFT) == 0);

    clockMs = clickCooldownUntil;
    updateTriggerObservation(true, 50);
    triggerTick();
    assert(clickPending);
    clockMs += 51;
    loop();
    assert(!clickPending && !clickHolding && (Mouse.buttons & MOUSE_LEFT) == 0);

    updateTriggerObservation(true, 50);
    triggerTick();
    assert(clickPending);
    clockMs += 51;
    updateTriggerObservation(true, 50);
    assert(!clickPending && !clickHolding && (Mouse.buttons & MOUSE_LEFT) == 0);
    triggerTick();
    assert(clickPending);
    setTriggerDryRun(true);
    assert(!clickPending && !clickHolding && (Mouse.buttons & MOUSE_LEFT) == 0);

    onButtonMask(HS_BTN_LEFT | HS_BTN_RIGHT | HS_BTN_NEXT);
    Hid.ready = false;
    loop();
    assert(Mouse.buttons == 0 && physButtons == 0 && !gateHeld());
    assert(!clickPending && !clickHolding && !trgEnabled);
    Hid.ready = true;
    loop();
    updateTriggerObservation(false, 50);
    updateTriggerObservation(true, 50);
    assert(!gateHeld() && !trgEnabled && !trgColor);

    onMouseMove(5, -4);
    botMove(2, 3);
    assert(hostX == 0 && hostY == 0);
    trgEnabled = true;
    botMove(2, 3);
    assert(hostX == 0 && hostY == 0);
    setTriggerDryRun(false);
    botMove(2, 3);
    assert(hostX == 2 && hostY == 3);
    stopTrigger();
    assert(hostX == 0 && hostY == 0 && pendX == 5 && pendY == -4);
    flushMoves();

    assert(!directInputAllowed());
    trgEnabled = true;
    onButtonMask(HS_BTN_NEXT);
    assert(directInputAllowed());
    clickPending = true;
    clickBoardControlled = false;
    clickAtMs = clockMs;
    onButtonMask(0);
    clickTick();
    assert(!clickPending && !clickHolding && Mouse.buttons == 0);

    assert(validPayloadLength(CMD_SET_TIMING, 4) && !validPayloadLength(CMD_SET_TIMING, 3));
    assert(validPayloadLength(CMD_TRIGGER_STATE, 3) && !validPayloadLength(CMD_TRIGGER_STATE, 2));
    assert(validPayloadLength(CMD_SET_GATE, 9) && !validPayloadLength(CMD_SET_GATE, 8));
    assert(validPayloadLength(CMD_FRAME_POLICY, 1) && !validPayloadLength(CMD_FRAME_POLICY, 0));
    assert(validPayloadLength(CMD_NOISE, maxPayloadSize));
    assert(!validPayloadLength(CMD_NOISE, maxPayloadSize + 1));
    assert(!validPayloadLength(CMD_SET_TIMING, maxPayloadSize + 1));

    Usb.state = 0;
    loop();
    loop();
    assert(usbBusDisconnects == 1 && mouseDisconnects == 2);
    Usb.state = USB_STATE_RUNNING;
    loop();
    onButtonMask(HS_BTN_MIDDLE);
    onButtonMask(0);
    onScroll(-2);
    sendStatsFrame();
    const auto &stats = RawHID.lastReport;
    assert(stats[37] == 1 && stats[38] == _BV(WDRF) && stats[39] == 7);
    assert(readLe16(stats + 40) == 1 && readLe16(stats + 42) == 2);
    assert(readLe16(stats + 44) == 0 && (int8_t)stats[46] == -2 && readLe16(stats + 47) == 1);
    assert(readLe16(stats + 49) == (HS_BTN_LEFT | HS_BTN_RIGHT | HS_BTN_MIDDLE | HS_BTN_NEXT));
    physicalWheelReports = UINT16_MAX;
    onScroll(1);
    assert(physicalWheelReports == UINT16_MAX);

    checkSampledStackAndFreshBoard();
    checkEepromRecovery();
    checkBoardRegistration();
    checkMouseReports();
    checkHostExpiry();
    checkSaturation();
    checkJournal();
    checkStandaloneRecovery();
    checkBootstrapRelease();
    checkPollRecovery();
    checkDescriptors();
    checkMotionTotals();
    checkSleepResume();
    checkMouseOnlyGesture();
    soak(argc > 1 ? std::atof(argv[1]) : 0);

    std::cout << "Firmware safety checks passed\n";
}
