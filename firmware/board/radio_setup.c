/* What the radio needs once after a reset: register values and a calibration.
 * All of it was copied from WCH's library with the help of iSLER.h from
 * https://github.com/cnlohr/ch32fun (MIT, see NOTICE). Each part names the
 * library function it comes from. What the bits mean is unknown unless a comment
 * says so. Keep the values and their order. */
#include "CH58x_common.h"
#include "board.h"
#include "radio_registers.h"

/* The highest step, LL_TX_POWEER_6_DBM in CH58xBLE_LIB.h. Where many devices send,
 * more of a weaker signal is lost. */
#define POWER_6_DBM 0x3Du

/* RFEND_Reset and RFEND_DevInit */
static void load_rf_registers(void)
{
	static const struct {
		uint8_t number;
		uint32_t clear, set;
	} values[] = {
		{ 18, 0x7707000F, 0xA4000009 }, { 19, 0x01000777, 0x02000333 },
		{ 20, 0x0000F000, 0x00004000 }, { 21, 0x0000100F, 0x0000008C },
		{ 15, 0xE700F000, 0x42008000 }, { 11, 0x07033000, 0x00722000 },
		{ 12, 0x700007FF, 0x50700000 }, { 14, 0x00F80000, 0x80880000 },
	};

	RF(3) = 0x1101;
	DelayUs(2);
	RF(3) = 0;
	DelayUs(2);
	RF(3) = 0x1101;
	RF(10) = 0x480;
	for (unsigned i = 0; i < sizeof(values) / sizeof(values[0]); i++)
		RF(values[i].number) = (RF(values[i].number) & ~values[i].clear) | values[i].set;
}

/* LLE_DevInit. Probably the times for switching between sending and receiving,
 * in pairs for the different PHYs. */
static void load_link_layer_registers(void)
{
	static const uint8_t values[] = { 0x8C, 0x76, 0x8C, 0x3C, 0x8C, 0x3C, 0x8C, 0x76 };

	for (unsigned i = 0; i < sizeof(values); i++)
		LL(5 + 2 * i) = values[i];
}

/* BB_DevInit, and then the values for the 1M PHY */
static void load_baseband_registers(void)
{
	BB_CONTROL |= BB_START_TX | 0x10000000;
	BB(13) = 0x1D0;
	BB_TX = POWER_6_DBM << 25 | 0x80010E78;
	sys_safe_access_enable();
	R16_AUX_POWER_ADJ |= 0x10;
	sys_safe_access_disable();

	BB_CONTROL = (BB_CONTROL & ~BB_PHY) | BB_PHY_1M;
	BB(4) = 0x3722D0;
	BB(5) = 0x8101901;
	BB(6) = 0x31624;
	BB(8) = 0x90083;
	BB(9) = 0x1006310;
	BB(10) = 0x28BE;
}

void radio_load_registers(void)
{
	load_rf_registers();
	load_link_layer_registers();
	load_baseband_registers();
}

/* ---- calibration */

/* The library calls these nCO and nGA. */
struct tuning {
	int capacitor;
	int gain;
};

/* The chip finds its settings for 2401 MHz + steps * 2 MHz. If it takes too long,
 * the library uses the values that are there, too. */
static struct tuning find_tuning(uint32_t steps)
{
	RF(1) &= ~1u;
	RF(14) = (RF(14) & ~0x1FF00u) | (0xBF + steps) << 8;
	RF(1) |= 1;
	for (int i = 0; i < 50000 && (RF(36) >> 25 & 3) != 3; i++)
		;
	return (struct tuning){ .capacitor = RF(36) & 0x3F, .gain = RF(37) >> 10 & 0x7F };
}

/* RF(40) to RF(52) are a table with four bits for each correction. */
static void set_correction(unsigned index, int value)
{
	volatile uint32_t *word = &RF(40 + index / 8);
	unsigned shift = index % 8 * 4;

	*word = (*word & ~(0xFu << shift)) | ((uint32_t)value & 0xF) << shift;
}

/* The library divides without a check. By zero, RISC-V's division gives -1, but in
 * C it is undefined. */
static int divide(int value, int by)
{
	return by ? value / by : -1;
}

/* RFEND_TXCtune and RFEND_TXFtune: measures the lowest, the middle and the
 * highest frequency and interpolates the corrections in between, first those for
 * the capacitor and then those for the gain. */
static void tune_transmitter(void)
{
	struct tuning low, middle, high;
	int below, above;

	RF(1) &= ~0x100u;
	RF(10) &= ~0x1000u;
	RF(11) &= ~0x10u;
	RF(2) |= 0x20000;
	RF(1) |= 0x10;
	low = find_tuning(0);
	high = find_tuning(40);
	middle = find_tuning(20);

	below = low.capacitor - middle.capacitor;
	above = middle.capacitor - high.capacitor;
	for (int i = 0; i < 40; i++)
		set_correction((unsigned)i, below * (39 - i) / 39);
	for (int i = 0; i < 42; i++)
		set_correction(40u + (unsigned)i, above * (i + 1) / 40);
	for (int i = 0; i < 11; i++)
		set_correction(82u + (unsigned)i, divide((middle.gain - high.gain) * (10 - i), above) | 8);
	for (int i = 0; i < 10; i++)
		set_correction(93u + (unsigned)i, divide((low.gain - middle.gain) * (i + 1), below));

	RF(1) &= ~0x11u;
	RF(10) |= 0x1000;
	RF(11) |= 0x10;
	RF(14) = (RF(14) & ~0x7F00003Fu) | (uint32_t)middle.gain << 24 | (uint32_t)middle.capacitor;
	RF(1) |= 0x100;
}

/* RFEND_RXFilter: the chip measures its filter and the result is written back. */
static void tune_receive_filter(void)
{
	RF(20) &= ~0x10000u;
	RF(2) |= 0x200000;
	RF(3) &= ~0x10u;
	DelayUs(1);
	RF(3) |= 0x10;
	RF(1) |= 0x1000;
	for (int i = 0; i < 50000 && !(RF(39) & 0x100); i++)
		;
	DelayUs(1);
	RF(20) = (RF(20) & ~0x1Fu) | 0x10000 | (RF(39) & 0x1F);
	RF(2) &= ~0x200000u;
}

/* RFEND_RXAdc */
static void start_receive_adc(void)
{
	RF(22) &= ~0x10000u;
	RF(2) |= 0x10000;
	RF(3) &= ~0x100u;
	RF(1) &= ~0x10000u;
	RF(3) |= 0x100;
	RF(1) |= 0x10000;
}

void radio_calibrate(void)
{
	tune_transmitter();
	tune_receive_filter();
	start_receive_adc();
}
