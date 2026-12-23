/* The time of day. The board has no 32 kHz crystal, so the real-time clock (RTC)
 * runs on the chip's RC oscillator, which is off by several percent. While the
 * badge is on, the time comes from the CPU's cycle counter, and thus from the 32 MHz
 * crystal. The RTC only covers the time while it is off.
 *
 * What the RTC counts in that time is corrected by its error. The error is measured
 * when the clock is set for the first time after a start: this shows how long the
 * badge was really off. It is kept in the data flash.
 *
 * Internally, times are in ticks of 1/32768 s since 2020. */
#include "CH58x_common.h"
#include "board.h"

#define SECOND 32768ULL
#define DAY (86400 * SECOND)
/* If the RTC is before this, it was reset and never set again. */
#define YEAR_2025 (1827 * DAY)

/* A page in the data flash. */
#define CALIBRATION_ADDRESS 0x7E00
#define CALIBRATION_MAGIC 0x434B4C43

struct calibration {
	uint32_t magic;
	uint32_t was_off;	/* whether off_at is valid */
	uint64_t off_at;	/* when the badge was switched off */
	uint32_t rate;		/* RTC ticks per million real ones while off, 0 if unknown */
	uint32_t check;
};

static __attribute__((aligned(4))) struct calibration calibration;
static bool is_set;

/* The time is counted from this moment, given as time and as cycle counter. */
static uint64_t anchor_ticks, anchor_cycles;

/* Until the clock is set for the first time after a start: how long the badge was
 * off according to the RTC, and the cycle counter at the start. */
static bool can_calibrate;
static uint64_t counted_off, started_at_cycles;

static uint32_t checksum(void)
{
	const uint32_t *word = (const uint32_t *)&calibration;
	uint32_t sum = 0;

	for (unsigned i = 0; i < offsetof(struct calibration, check) / 4; i++)
		sum = (sum << 5 | sum >> 27) ^ word[i];
	return sum;
}

static void save(void)
{
	calibration.magic = CALIBRATION_MAGIC;
	calibration.check = checksum();
	/* These mask the interrupts by themselves, see flash_begin in board.c. */
	leds_pause();
	EEPROM_ERASE(CALIBRATION_ADDRESS, EEPROM_PAGE_SIZE);
	EEPROM_WRITE(CALIBRATION_ADDRESS, &calibration, sizeof(calibration));
	leds_resume();
}

/* The RTC counts ticks, units of two seconds, and days. */
static uint64_t rtc_read(void)
{
	uint32_t day, two_seconds, ticks;

	do {
		day = R32_RTC_CNT_DAY & 0x3FFF;
		two_seconds = R16_RTC_CNT_2S;
		ticks = R16_RTC_CNT_32K;
	} while (day != (R32_RTC_CNT_DAY & 0x3FFF) || two_seconds != R16_RTC_CNT_2S);
	return day * DAY + two_seconds * 2 * SECOND + ticks;
}

static void rtc_load(uint32_t value, uint8_t part)
{
	uint32_t enabled;

	/* Protected registers can only be written for a few cycles after this. */
	SYS_DisableAllIrq(&enabled);
	sys_safe_access_enable();
	R32_RTC_TRIG = value;
	R8_RTC_MODE_CTRL |= part;
	sys_safe_access_disable();
	SYS_RecoverIrq(enabled);
}

/* The RTC takes over a value with its own slow clock, days and time of day one after
 * the other, and sometimes that needs a second attempt. If all of them fail, the RTC
 * stays wrong until the next call. */
static void rtc_write(uint64_t ticks)
{
	enum { ATTEMPTS = 5, SPINS = 20000 };	/* a tick is 1831 cycles */
	uint32_t day = (uint32_t)(ticks / DAY);

	for (int try = 0; try < ATTEMPTS; try++) {
		for (int i = 0; i < SPINS && !(R8_CK32K_CONFIG & RB_32K_CLK_PIN); i++)
			;
		rtc_load(day, RB_RTC_LOAD_HI);
		for (int i = 0; i < SPINS; i++) {
			if (!(R8_RTC_MODE_CTRL & RB_RTC_LOAD_HI) && (R32_RTC_CNT_DAY & 0x3FFF) == day) {
				rtc_load((uint32_t)(ticks % DAY), RB_RTC_LOAD_LO);
				return;
			}
		}
	}
}

static void anchor(uint64_t ticks)
{
	anchor_ticks = ticks;
	anchor_cycles = board_cycles();
}

static uint64_t now(void)
{
	return anchor_ticks + (board_cycles() - anchor_cycles) * SECOND / FREQ_SYS;
}

bool clock_get(uint64_t *millis)
{
	*millis = now() * 1000 / SECOND;
	return is_set;
}

/* ticks is the right time now. */
static void calibrate(uint64_t ticks)
{
	uint64_t started_at, rate, known = calibration.rate;

	if (!can_calibrate)
		return;
	can_calibrate = false;
	started_at = ticks - (board_cycles() - started_at_cycles) * SECOND / FREQ_SYS;
	if (started_at < calibration.off_at + 600 * SECOND)
		return;
	rate = counted_off * 1000000 / (started_at - calibration.off_at);
	if (rate > 500000 && rate < 1500000) {
		/* After a trip or a change to summer time, the new time says nothing about the
		 * oscillator. The next one then counts as the first. */
		bool is_plausible = !known || (rate > known * 98 / 100 && rate < known * 102 / 100);

		calibration.rate = is_plausible ? (uint32_t)rate : 0;
		save();
	}
}

void clock_set(uint64_t millis)
{
	uint64_t ticks = millis * SECOND / 1000;

	calibrate(ticks);
	rtc_write(ticks);
	anchor(ticks);
	is_set = true;
}

/* Every ten minutes, moves the anchor, so that the product in now() cannot overflow,
 * and corrects the RTC, in case the battery is removed. */
void clock_poll(void)
{
	if (board_cycles() - anchor_cycles > 600ULL * FREQ_SYS) {
		anchor(now());
		if (is_set)
			rtc_write(now());
	}
}

void clock_power_off(void)
{
	if (!is_set)
		return;
	rtc_write(now());
	calibration.was_off = true;
	calibration.off_at = now();
	save();
}

void clock_init(void)
{
	uint64_t ticks;

	sys_safe_access_enable();
	R8_CK32K_CONFIG &= ~(RB_CLK_OSC32K_XT | RB_CLK_XT32K_PON);
	sys_safe_access_enable();
	R8_CK32K_CONFIG |= RB_CLK_INT32K_PON;
	sys_safe_access_disable();
	Calibration_LSI(Level_128);

	EEPROM_READ(CALIBRATION_ADDRESS, &calibration, sizeof(calibration));
	if (calibration.magic != CALIBRATION_MAGIC || calibration.check != checksum())
		memset(&calibration, 0, sizeof(calibration));

	ticks = rtc_read();
	is_set = ticks > YEAR_2025;
	if (is_set && calibration.was_off && ticks >= calibration.off_at) {
		counted_off = ticks - calibration.off_at;
		started_at_cycles = board_cycles();
		can_calibrate = true;
		if (calibration.rate) {
			ticks = calibration.off_at + counted_off * 1000000 / calibration.rate;
			rtc_write(ticks);
		}
	}
	anchor(ticks);
	if (calibration.was_off) {
		calibration.was_off = false;
		save();
	}
}
