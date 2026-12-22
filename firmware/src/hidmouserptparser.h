#if !defined(__HIDMOUSERPTPARSER_H__)

#define __HIDMOUSERPTPARSER_H__

#include <usbhid.h>

// Weak callbacks implemented in main.cpp.
//   onButtonMask    - the whole button byte of every mouse report; main.cpp
//                     merges it with the bot's left button, so the bot can
//                     never cancel a button the user is physically holding.
//   onButtonDown/Up - per-button edges, kept for sketches that want them.
void onButtonMask(uint16_t buttons) __attribute__((weak));
void onButtonUp(uint16_t buttonId) __attribute__((weak));
void onButtonDown(uint16_t buttonId) __attribute__((weak));
void onMouseMove(int16_t xMovement, int16_t yMovement) __attribute__((weak));
void onScroll(int8_t scrollValue) __attribute__((weak));

#if DEBUG_SERIAL
// Debug flag for raw byte dump (Serial Monitor).
extern bool debugRaw;
#endif

// How many report lengths the learner/DIAG tracks (lengths 0..15).
#define RPT_MAX_TRACKED_LEN 16
// Bytes of every distinct report length kept for the DIAG dump.
#define RPT_SAMPLE_BYTES    4
// Two frames of the same length closer than this are a "live pointer stream".
// 200 ms keeps any real mouse (even a 5 Hz power-saving one) trusted while a
// periodic charging/battery status frame (typically 0.5-2 Hz) stays untrusted.
#define RPT_TRUST_GAP_MS    200
// Only structurally valid frames are eligible during bootstrap.
#define RPT_BOOTSTRAP_MS    150
// pseudo-length of the sampler's summary frame (carries the total count)
#define RPT_SUMMARY_LEN     0xFF

// Inspect only a complete, single-page mouse descriptor. Other layouts keep
// the existing length learner, including composite gaming receivers.
class MouseDescriptor : public USBReadParser {
public:
    uint8_t length = 0, reportId = 0, buttonMask = 0xFF;
    void Parse(uint16_t size, const uint8_t *data, const uint16_t &offset) override;
};

inline void countEvent(uint16_t &counter) {
    if (counter != UINT16_MAX) ++counter;
}

class HIDMouseReportParser : public HIDReportParser
{
	uint8_t previousButtonsState;
	uint8_t forwardedLength;
	uint32_t learnerStartMs;
	bool shouldForward(uint8_t len, uint32_t now);
public:
	HIDMouseReportParser(void *);

	// --- report framing learner ------------------------------------------
	// A mouse interface can emit frames that are NOT mouse reports (battery /
	// charging status, vendor keep-alives). The USB Host Shield library never
	// sets bHasReportId, so every frame of the interface reaches this parser,
	// and forwarding a status frame moved the cursor and pressed buttons on its
	// own ("periodically jerks left and middle-clicks while charging").
	//
	// A real pointer stream is continuous: two frames of the mouse report
	// length arrive within a couple of milliseconds of each other. A status
	// frame is periodic and lonely. So a length becomes "trusted" only when it
	// has been seen twice within RPT_TRUST_GAP_MS, and after that only the
	// trusted length with the most frames (the mouse) is forwarded.
	//
	// A pinned length (CMD_FRAME_POLICY) overrides the learner completely.
	uint16_t lenVotes[RPT_MAX_TRACKED_LEN];
	uint32_t lenLastSeen[RPT_MAX_TRACKED_LEN];
	uint8_t  lenFirst[RPT_MAX_TRACKED_LEN][RPT_SAMPLE_BYTES];
	uint8_t  lenLast[RPT_MAX_TRACKED_LEN][RPT_SAMPLE_BYTES];
	// trustedMask = learnedMask | the active pin bit. learnedMask is the
	// evidence: lengths that qualified on their own with two frames within
	// RPT_TRUST_GAP_MS. setPinnedLen() adds only the pin bit; unpinning removes
	// it again unless the learner has independently qualified that length.
	uint16_t trustedMask;
	uint16_t learnedMask;
	uint16_t totalReports;         // v6 counters wrap for host rate calculations
	uint16_t droppedReports;
	uint16_t malformedReports;     // saturates, survives unplug/replug
	uint16_t learningDrops = 0, otherDrops = 0, pinnedDrops = 0;
	uint8_t layoutLength = 0, layoutId = 0, layoutMask = 0xFF;
	bool sleeping = false;
	uint8_t  pinnedLen;            // 0 = automatic, 3..15 = exact payload length
	uint8_t  lastLen;
	uint8_t  lastFlags;            // 0x01 forwarded, 0x02 dropped, 0x04 untrusted

	void resetLearner(bool disconnected = false);
	void startBootstrap();
	static bool validPolicy(uint8_t len) {
		return len == 0 || (len >= 3 && len < RPT_MAX_TRACKED_LEN);
	}
	void setPinnedLen(uint8_t len);
	// True when a length is trusted only because it is the active pin (no
	// learner evidence). Used by the read-only DIAG flags.
	bool pinOnlyTrusted(uint8_t len) const {
		return len == pinnedLen && len != 0 && !((learnedMask >> len) & 1);
	}
	uint8_t trustedLength();       // trusted length with the most frames (0 if none)
	uint8_t activeLength();        // pinned length, else the trusted one

	virtual void Parse(USBHID *hid, bool is_rpt_id, uint8_t len, uint8_t *buf);
};

#endif//__HIDMOUSERPTPARSER_H__
