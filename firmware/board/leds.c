/* The LED matrix. It is charlieplexed: 23 pins drive 44 x 11 LEDs, because any pin
 * can be high, low or disconnected. Two neighbouring columns form a group, whose
 * 22 LEDs connect one pin with each of the 22 others. The groups take turns: the
 * pin of the group is high, and the pins of the LEDs to be lit are low.
 *
 * Brightness is binary code modulation: a group is lit once for each bit that is
 * set in the brightness of its LEDs, for a time proportional to the value of the
 * bit. Bit 0 would be too short to switch. It is as long as bit 1, but only shown
 * in every other frame. Showing it less often would flicker.
 *
 * Text has few different levels. A group with fewer of them than bits is lit once for
 * each level instead, with all LEDs that are at least that bright, for as long as the
 * level is above the next lower one. Every time costs an interrupt.
 *
 * All LEDs of a group share the current of one pin. The more are lit, the less
 * each one gets: about 1 / (n + SHARED_LOAD). The time is stretched by the same
 * factor, so a pixel looks the same whatever is lit next to it. A picture with
 * few lit pixels therefore takes less time, repeats more often and is brighter,
 * until MIN_FRAME_CYCLES limits it. */
#include <stdatomic.h>
#include "CH58x_common.h"
#include "board.h"

#define PINS 23
#define GROUPS (LED_COLS / 2)
#define BITS 8

/* Fits the measured voltage at the low side of the LEDs. */
#define SHARED_LOAD 5
/* For bit 1 and one LED. Full brightness is 252, which is bits 2 to 7, or 2 + 4 +
 * ... + 64 = 126 times bit 1. With all LEDs lit, a frame takes 22 groups * 126 *
 * (22 + SHARED_LOAD) * 7 cycles, which is 114 frames per second at 60 MHz. */
#define UNIT_CYCLES 7
#define MIN_FRAME_CYCLES (FREQ_SYS / 230)
/* Slots up to this length end by busy-waiting in the interrupt that began them. */
#define BUSY_WAIT_CYCLES 400
/* Measured time until the LEDs really change, after the timer has expired and
 * after a busy-wait. */
#define TIMER_LATENCY 260
#define BUSY_WAIT_LATENCY 40
/* Slots longer than this vary in length. */
#define JITTER_MIN_CYCLES 2500
/* Until the interrupt checks again whether the radio is busy. */
#define RADIO_RETRY_CYCLES 500

/* Pins of both ports in one word: port B as it is, and port A shifted to bits that
 * the LEDs on port B do not use. */
#define A_SHIFT 12
#define A(n) ((uint32_t)GPIO_Pin_##n << A_SHIFT)
#define B(n) ((uint32_t)GPIO_Pin_##n)
#define ALL_A (GPIO_Pin_4 | GPIO_Pin_10 | GPIO_Pin_11 | GPIO_Pin_12 | GPIO_Pin_15)
#define ALL_B 0x3CF3FFu

/* In the RAM, as the flash is slow to read. Without the section, the compiler treats
 * what never changes as a constant. */
__attribute__((section(".data.pins")))
static uint32_t pins[PINS] = {
	A(15), B(18), B(0),  B(7),  A(12), A(10), A(11), B(9),
	B(8),  B(15), B(14), B(13), B(12), B(5),  A(4),  B(3),
	B(4),  B(2),  B(1),  B(6),  B(21), B(20), B(19),
};

#define MAX_SLOTS (GROUPS * BITS)
/* Marks a slot that is only shown in every other frame. */
#define ALTERNATES 0x80

/* A slot is the time in which one group shows the same LEDs. A frame lists the slots
 * in the order in which they are shown. */
struct frame {
	uint32_t low[MAX_SLOTS];	/* the pins that are low */
	uint16_t cycles[MAX_SLOTS];
	uint8_t group[MAX_SLOTS];	/* may have ALTERNATES */
	uint8_t slots;
};

/* A double buffer. The interrupt reads frames[shown]. The main loop fills the
 * other one, but only while pending is false, and then sets pending. At the end of
 * a frame the interrupt swaps them and clears pending. */
static struct frame frames[2];
static volatile uint8_t shown;
static volatile bool pending;
static volatile bool paused = true;

__HIGH_CODE
static void release(void)
{
	R32_PA_DIR &= ~ALL_A;
	R32_PB_DIR &= ~ALL_B;
}

__HIGH_CODE
static void light(uint32_t high, uint32_t low)
{
	uint32_t a = (high | low) >> A_SHIFT & ALL_A;
	uint32_t b = (high | low) & ALL_B;

	release();
	R32_PA_OUT = (R32_PA_OUT & ~ALL_A) | (high >> A_SHIFT & ALL_A);
	R32_PB_OUT = (R32_PB_OUT & ~ALL_B) | (high & ALL_B);
	/* For an output, this register turns on the strong driver, but for an input
	 * the pull-down resistor. */
	R32_PA_PD_DRV = (R32_PA_PD_DRV & ~ALL_A) | a;
	R32_PB_PD_DRV = (R32_PB_PD_DRV & ~ALL_B) | b;
	R32_PA_DIR |= a;
	R32_PB_DIR |= b;
}

/* LEDs of a group that are lit together. */
struct lit {
	uint32_t low;
	uint8_t count;
	uint8_t level;
};

/* weight is the time for one LED, in multiples of bit 1. */
__HIGH_CODE
static void add_slot(struct frame *frame, int group, const struct lit *lit, uint32_t weight)
{
	frame->low[frame->slots] = lit->low;
	frame->cycles[frame->slots] = (uint16_t)((lit->count + SHARED_LOAD) * UNIT_CYCLES * weight);
	frame->group[frame->slots] = (uint8_t)group;
	frame->slots++;
}

/* One slot for each level. An LED is also lit in the slots of all lower levels. */
__HIGH_CODE
static void add_levels(struct frame *frame, int group, const uint8_t brightness[PINS])
{
	struct lit levels[BITS - 1];	/* ascending */
	int count = 0;

	for (int pin = 0; pin < PINS; pin++) {
		uint8_t level = brightness[pin] >> 1;
		int at = count;

		if (!level)
			continue;
		while (at > 0 && levels[at - 1].level >= level)
			at--;
		if (at == count || levels[at].level != level) {
			for (int i = count++; i > at; i--)
				levels[i] = levels[i - 1];
			levels[at] = (struct lit){ .level = level };
		}
		levels[at].low |= pins[pin];
		levels[at].count++;
	}
	for (int i = count - 2; i >= 0; i--) {
		levels[i].low |= levels[i + 1].low;
		levels[i].count += levels[i + 1].count;
	}
	for (int i = 0; i < count; i++)
		add_slot(frame, group, &levels[i], levels[i].level - (i ? levels[i - 1].level : 0u));
}

/* One slot for each bit from bit 1. */
__HIGH_CODE
static void add_bits(struct frame *frame, int group, const uint8_t brightness[PINS])
{
	struct lit bits[BITS - 1] = { 0 };

	for (int pin = 0; pin < PINS; pin++) {
		struct lit *lit = bits;

		for (uint32_t left = brightness[pin] >> 1; left; left >>= 1, lit++) {
			if (left & 1) {
				lit->low |= pins[pin];
				lit->count++;
			}
		}
	}
	for (int bit = 0; bit < BITS - 1; bit++) {
		if (bits[bit].count)
			add_slot(frame, group, &bits[bit], 1u << bit);
	}
}

/* From the top, the LEDs of a group alternate between its two columns. */
__HIGH_CODE
static void add_group(struct frame *frame, int group, const uint8_t picture[][LED_ROWS],
		      uint32_t scale)
{
	uint8_t brightness[PINS] = { 0 };
	struct lit lowest = { 0 };
	uint32_t seen[(1 << BITS) / 2 / 32] = { 0 };
	uint32_t used = 0;
	int surplus = 0;	/* of levels over bits */

	for (int led = 0; led < PINS - 1; led++) {
		/* The board swaps the top LEDs of the first two columns. */
		int side = (led & 1) ^ (group == 0 && led < 2);
		uint32_t level = picture[group * 2 + side][led / 2];
		int pin = led < group ? led : led + 1;
		uint32_t amount;

		if (!level)
			continue;
		/* Squared, as the eye sees about the square root of the light.
		 * sim/src/lib.rs calculates the same. */
		amount = (level * level * scale + 0x800000) >> 24;
		brightness[pin] = (uint8_t)amount;
		if (amount & 1) {
			lowest.low |= pins[pin];
			lowest.count++;
		}
		amount >>= 1;
		if (amount && !(seen[amount / 32] >> amount % 32 & 1)) {
			seen[amount / 32] |= 1u << amount % 32;
			surplus++;
		}
		used |= amount;
	}
	if (lowest.count)
		add_slot(frame, group | ALTERNATES, &lowest, 1);
	for (; used; used >>= 1)
		surplus -= used & 1;
	if (surplus <= 0)
		add_levels(frame, group, brightness);
	else
		add_bits(frame, group, brightness);
}

__HIGH_CODE
void leds_show(const uint8_t levels[LED_COLS][LED_ROWS], uint8_t max)
{
	static uint8_t last[LED_COLS][LED_ROWS], last_max;
	uint32_t scale = (uint32_t)max * max;
	bool is_new = max != last_max;
	struct frame *frame;

	if (pending)
		return;
	last_max = max;
	for (int col = 0; col < LED_COLS; col++) {
		for (int row = 0; row < LED_ROWS; row++) {
			is_new |= levels[col][row] != last[col][row];
			last[col][row] = levels[col][row];
		}
	}
	if (!is_new)
		return;
	frame = &frames[!shown];
	frame->slots = 0;
	for (int group = 0; group < GROUPS; group++)
		add_group(frame, group, levels, scale);
	/* The interrupt may read the frame as soon as pending is set, so the
	 * compiler must not write it later. */
	atomic_signal_fence(memory_order_release);
	pending = true;
}

/* From 0 to 255. Without jitter, the LEDs can switch in step with the radio events
 * for seconds, and Bluetooth connections break. */
__HIGH_CODE
static uint32_t jitter(void)
{
	static uint16_t random = 0xACE1;

	random ^= random << 7;
	random ^= random >> 9;
	random ^= random << 8;
	return random & 0xff;
}

/* Prepared by one interrupt for the following one. */
static struct {
	uint32_t high, low, cycles;
} next;

/* How long the current frame has taken so far. */
static uint32_t frame_cycles;

/* Neighbouring groups alternate in different frames. */
__HIGH_CODE
static bool is_due(unsigned group, uint32_t round)
{
	return !(group & ALTERNATES) || (round + group) % 2;
}

/* Prepares the next slot, or a dark one to fill up a short frame. */
__HIGH_CODE
static void prepare_next(void)
{
	static uint8_t slot;
	static uint32_t round;
	const struct frame *frame = &frames[shown];

	while (slot < frame->slots && !is_due(frame->group[slot], round))
		slot++;
	if (slot == frame->slots) {
		uint32_t rest = 0;

		if (frame_cycles + BUSY_WAIT_CYCLES < MIN_FRAME_CYCLES)
			rest = MIN_FRAME_CYCLES - frame_cycles;
		slot = 0;
		frame_cycles = 0;
		round++;
		if (pending) {
			shown = !shown;
			pending = false;
			frame = &frames[shown];
		}
		/* If the first slot is not due, a dark one goes first, and the next
		 * call looks for one that is. */
		if (rest || !frame->slots || !is_due(frame->group[0], round)) {
			next.high = 0;
			next.low = 0;
			next.cycles = rest + BUSY_WAIT_CYCLES + jitter();
			return;
		}
	}
	next.high = pins[frame->group[slot] & ~ALTERNATES];
	next.low = frame->low[slot];
	next.cycles = frame->cycles[slot];
	/* Centred on zero, to keep the brightness. */
	if (next.cycles > JITTER_MIN_CYCLES)
		next.cycles += jitter() - 128;
	frame_cycles += next.cycles;
	slot++;
}

/* The timer expires this many cycles from now. */
__HIGH_CODE
static void set_timer(uint32_t cycles)
{
	R32_TMR0_CNT_END = R32_TMR0_COUNT + cycles;
}

__INTERRUPT
__HIGH_CODE
void TMR0_IRQHandler(void)
{
	bool is_short;

	R8_TMR0_INT_FLAG = TMR0_3_IT_CYC_END;
	/* The timer is already counting again and must not reach its old end before
	 * the right one is known. */
	set_timer(MIN_FRAME_CYCLES);
	if (paused)
		return;
	if (radio_is_busy()) {
		/* Dark, because a group that stays lit is seen as a bright line. The
		 * time is taken from what fills up a short frame. */
		release();
		set_timer(RADIO_RETRY_CYCLES);
		frame_cycles += RADIO_RETRY_CYCLES;
		return;
	}
	light(next.high, next.low);
	is_short = next.cycles <= BUSY_WAIT_CYCLES;
	if (is_short) {
		uint32_t began_at = (uint32_t)SysTick->CNT;

		while ((uint32_t)SysTick->CNT - began_at + BUSY_WAIT_LATENCY < next.cycles)
			;
		release();
	} else {
		set_timer(next.cycles - TIMER_LATENCY);
	}
	prepare_next();
	/* Stays dark for a while, so that radio and USB interrupts can run. */
	if (is_short)
		set_timer(BUSY_WAIT_CYCLES);
}

void leds_pause(void)
{
	paused = true;
	release();
}

void leds_resume(void)
{
	paused = false;
	set_timer(BUSY_WAIT_CYCLES);
}

void leds_init(void)
{
	TMR0_TimerInit(MIN_FRAME_CYCLES);
	TMR0_ITCfg(ENABLE, TMR0_3_IT_CYC_END);
	/* The highest priority: if the radio or USB delayed this interrupt, a group
	 * would stay lit for too long. */
	PFIC_SetPriority(TMR0_IRQn, 0x00);
	PFIC_EnableIRQ(TMR0_IRQn);
	leds_resume();
}
