/* The Bluetooth radio. WCH does not document it: what is known comes from their
 * library and from iSLER.h, see radio_registers.h.
 *
 * The hardware adds preamble, access address and CRC, whitens the data and keeps
 * the 150 us between a packet and its reply. Once started, it alternates between
 * sending and receiving until it is stopped. After each packet comes an
 * interrupt, in which the Bluetooth stack in ble/ prepares the next step: a reply
 * has to be in its buffer before the 150 us are over. The stack also gets one
 * alarm. All times are counts of a 2 MHz clock, which wraps after 35 minutes.
 *
 * Functions marked __HIGH_CODE run from RAM. From flash they would be too slow. */
#include <stdatomic.h>
#include "CH58x_common.h"
#include "board.h"
#include "radio_registers.h"

#define MICROSECOND 2
/* From turning the transmitter on until it can send. */
#define TX_WARMUP (80 * MICROSECOND)
/* When the next packet begins, counted from the end of the last one, and when its
 * access address has been received. */
#define NEXT_BEGINS (140 * MICROSECOND)
#define NEXT_FOUND (200 * MICROSECOND)
/* Of radio_wait_for_pause, in milliseconds: a scan has no pauses. */
#define LONGEST_WAIT 20

/* Room for the longest packet that a sender can announce, and for what the radio
 * writes behind it. */
static __attribute__((aligned(4))) uint8_t rx_buffer[2 + 255 + 15];
static __attribute__((aligned(4))) uint8_t tx_buffer[2 + RADIO_MAX_PAYLOAD];
static bool is_sending;
static uint32_t last_packet_at;

__HIGH_CODE
uint32_t radio_now(void)
{
	return ~LL_CLOCK;
}

__HIGH_CODE
void radio_set_alarm(uint32_t at)
{
	int32_t left = (int32_t)(at - radio_now());

	RF_POWER |= RF_POWER_TIMERS;
	LL_INTERRUPTS &= ~LL_ALARM_DONE;
	LL_ALARM = left > MICROSECOND ? (uint32_t)left : MICROSECOND;
	LL_STATUS = LL_ALARM_DONE;
	LL_INTERRUPTS |= LL_ALARM_DONE;
}

/* ---- sending and receiving */

__HIGH_CODE
bool radio_is_busy(void)
{
	uint32_t since = radio_now() - last_packet_at;

	if (BB_STATUS & BB_RECEIVING)
		return true;
	return LL_COMMAND & LL_ACTIVE && since > NEXT_BEGINS && (is_sending || since < NEXT_FOUND);
}

__HIGH_CODE
static void set_mode(uint32_t mode)
{
	BB_CONTROL = (BB_CONTROL & ~BB_MODE) | BB_MODE_ON;
	RF_POWER |= RF_POWER_ON;
	LL_MODE = mode;
}

__HIGH_CODE
void radio_stop(void)
{
	if (LL_COMMAND & LL_ACTIVE) {
		LL_MODE &= ~LL_MODE_RUNNING;
		LL_COMMAND |= LL_STOP;
		for (int i = 0; i < 20 && (LL_COMMAND & LL_ACTIVE); i++)
			;
	}
	BB_CONTROL = (BB_CONTROL & ~BB_MODE) | BB_MODE_OFF;
	RF_POWER = (RF_POWER & ~RF_POWER_ON) | RF_POWER_TIMERS;
	LL_MODE = LL_MODE_OFF;
	is_sending = false;
	BB_STATUS &= ~(BB_RECEIVING | BB_CRC_ERROR);
	LL_STATUS = LL_TX_DONE | LL_RX_DONE;
}

void radio_off(void)
{
	radio_stop();
	RF_POWER &= ~RF_POWER_ON;
}

__HIGH_CODE
static void tune(uint8_t channel, uint32_t access_address, uint32_t crc_init)
{
	RF_SYNTHESIZER &= ~RF_MANUAL_FREQUENCY;
	BB_CONTROL = (BB_CONTROL & ~BB_CHANNEL) | channel;
	BB_ACCESS_ADDRESS = access_address;
	BB_CRC_INIT = crc_init;
	LL_SWITCHING |= LL_AUTO;
}

__HIGH_CODE
static void prepare_receiving(void)
{
	BB_STATUS &= ~(BB_RECEIVING | BB_CRC_ERROR);
	LL_RX_BUFFER = (uint32_t)rx_buffer;
}

__HIGH_CODE
static void prepare_sending(uint8_t header, const uint8_t *payload, uint8_t len)
{
	tx_buffer[0] = header;
	tx_buffer[1] = len;
	memcpy(tx_buffer + 2, payload, len);
	/* The radio reads the buffer: the compiler must not write it later. */
	atomic_signal_fence(memory_order_release);
	LL_TX_BUFFER = (uint32_t)tx_buffer;
}

__HIGH_CODE
static void release_sending(void)
{
	is_sending = true;
	BB_CONTROL |= BB_START_TX;
	BB_TX &= ~BB_TX_HOLD;
}

__HIGH_CODE
void radio_start_listening(uint8_t channel, uint32_t access_address, uint32_t crc_init)
{
	radio_stop();
	tune(channel, access_address, crc_init);
	prepare_receiving();
	LL_COMMAND = LL_RX;
	set_mode(LL_MODE_RX);
}

__HIGH_CODE
void radio_start_sending(uint8_t channel, uint32_t access_address, uint32_t crc_init, uint8_t header,
			 const uint8_t *payload, uint8_t len)
{
	uint32_t began_at;

	radio_stop();
	BB_TX = (BB_TX & ~BB_TX_HOLD) | BB_TX_HOLD_ON;
	tune(channel, access_address, crc_init);
	set_mode(LL_MODE_TX);
	began_at = radio_now();
	prepare_sending(header, payload, len);
	prepare_receiving();
	while (radio_now() - began_at < TX_WARMUP)
		;
	release_sending();
	LL_COMMAND = LL_TX;
}

__HIGH_CODE
void radio_reply(uint8_t header, const uint8_t *payload, uint8_t len)
{
	prepare_sending(header, payload, len);
	set_mode(LL_MODE_TX);
	release_sending();
}

__HIGH_CODE
void radio_keep_listening(void)
{
	is_sending = false;
	prepare_receiving();
	set_mode(LL_MODE_RX);
}

__INTERRUPT
__HIGH_CODE
void LLE_IRQHandler(void)
{
	uint32_t now = radio_now();
	uint32_t status = LL_STATUS & LL_INTERRUPTS;

	board_wake();
	/* Not the alarm: the stack may replace it before it is handled below. */
	LL_STATUS = status & ~LL_ALARM_DONE;
	if (status & LL_CLOCK_DONE)
		LL_CLOCK = ~0u;
	if ((status & LL_TX_DONE) && (status & LL_RX_DONE)) {
		/* Too late to reply: interrupts were masked for more than a packet,
		 * as while flash is written. The alarm lets the stack go on. */
		radio_stop();
	} else if (status & LL_TX_DONE) {
		last_packet_at = now;
		ble_sent(now);
	} else if (status & LL_RX_DONE) {
		bool has_crc_error = BB_STATUS & BB_CRC_ERROR;
		int8_t rssi = (int8_t)(BB_RSSI >> BB_RSSI_SHIFT);

		last_packet_at = now;
		BB_STATUS &= ~(BB_RECEIVING | BB_CRC_ERROR);
		BB_TX = (BB_TX & ~BB_TX_HOLD) | BB_TX_HOLD_ON;
		ble_received(now, rx_buffer, has_crc_error ? 0 : 2u + rx_buffer[1], rssi);
	}
	if (LL_STATUS & LL_INTERRUPTS & LL_ALARM_DONE) {
		LL_INTERRUPTS &= ~LL_ALARM_DONE;
		ble_alarm_fired();
	}
}

/* ---- for the rest of the badge */

void radio_wait_for_pause(uint32_t millis)
{
	uint32_t began_at = board_millis();

	while ((LL_COMMAND & LL_ACTIVE ||
		(LL_INTERRUPTS & LL_ALARM_DONE && LL_ALARM < millis * 1000 * MICROSECOND)) &&
	       board_millis() - began_at < LONGEST_WAIT)
		;
}

void radio_lock(void)
{
	PFIC_DisableIRQ(BLEL_IRQn);
}

void radio_unlock(void)
{
	PFIC_EnableIRQ(BLEL_IRQn);
}

void radio_init(void)
{
	LL_INTERRUPTS = 0;
	radio_load_registers();
	set_mode(LL_MODE_TUNE);
	radio_calibrate();
	LL_CLOCK = ~0u;
	radio_off();
	LL_STATUS = 0xFFFF;
	LL_INTERRUPTS = LL_TX_DONE | LL_RX_DONE | LL_CLOCK_DONE;
	PFIC_SetPriority(BLEL_IRQn, 0x80);	/* below the LEDs, see leds_init */
	PFIC_EnableIRQ(BLEL_IRQn);
}
