/* USB as a serial port (CDC ACM): no system needs a driver, and browsers can open
 * it with Web Serial. The bytes in both directions are a stream of packets, see
 * core/src/protocol.rs.
 *
 * Endpoint 0 handles the control requests with which the host sets up the device,
 * and endpoint 1 carries the data. An endpoint is given a buffer and then answers
 * the host by itself: with ACK and data, or with NAK ("not now") until the program
 * is done. After each transfer comes an interrupt. DATA0 and DATA1 alternate, so
 * that both sides notice a repeated packet.
 *
 * The descriptors are laid out as in chapter 9 of the USB 2.0 specification and
 * in "Class Definitions for Communication Devices" (CDC). */
#include <stdatomic.h>
#include "CH58x_common.h"
#include "board.h"

/* CDC PSTN subclass, requests */
#define CDC_SET_LINE_CODING 0x20
#define CDC_GET_LINE_CODING 0x21
#define CDC_SET_CONTROL_LINE_STATE 0x22
#define CDC_SEND_BREAK 0x23

#define DATA_IN 0x81
#define DATA_OUT 0x01
#define NOTIFICATION_IN 0x82

#define BULK 2
#define INTERRUPT 3

#define PIN_MINUS GPIO_Pin_10	/* port B, the data line that is low while the bus is idle */

static const uint8_t device_descriptor[] = {
	18, USB_DESCR_TYP_DEVICE, 0x10, 0x01,	/* USB 1.1 */
	2, 0, 0, PACKET,			/* class CDC */
	0x16, 0x04, 0x20, 0x50,			/* 0416:5020, as the original firmware */
	0x00, 0x03,				/* version 3.0 */
	0, 1, 0, 1,				/* string 1 is the product */
};

static const uint8_t configuration_descriptor[] = {
	9, USB_DESCR_TYP_CONFIG, 67, 0, 2, 1, 0, 0x80, 100,	/* 200 mA from the bus */
	9, USB_DESCR_TYP_INTERF, 0, 0, 1, 2, 2, 0, 0,		/* 0: CDC, ACM */
	5, USB_DESCR_TYP_CS_INTF, 0, 0x10, 0x01,		/* CDC 1.1 */
	5, USB_DESCR_TYP_CS_INTF, 1, 0, 1,			/* no call management */
	4, USB_DESCR_TYP_CS_INTF, 2, 2,				/* has a line coding */
	5, USB_DESCR_TYP_CS_INTF, 6, 0, 1,			/* 0 controls 1 */
	7, USB_DESCR_TYP_ENDP, NOTIFICATION_IN, INTERRUPT, 8, 0, 255,
	9, USB_DESCR_TYP_INTERF, 1, 0, 2, 10, 0, 0, 0,		/* 1: CDC data */
	7, USB_DESCR_TYP_ENDP, DATA_IN, BULK, PACKET, 0, 0,
	7, USB_DESCR_TYP_ENDP, DATA_OUT, BULK, PACKET, 0, 0,
};
_Static_assert(sizeof(configuration_descriptor) == 67, "wTotalLength");

static const uint8_t languages[] = { 4, USB_DESCR_TYP_STRING, 0x09, 0x04 };	/* English */
static const uint8_t product[] = {
	18, USB_DESCR_TYP_STRING,
	'l', 0, 'e', 0, 'd', 0, 'b', 0, 'a', 0, 'd', 0, 'g', 0, 'e', 0,
};

static __attribute__((aligned(4))) uint8_t ep0[PACKET];
static __attribute__((aligned(4))) uint8_t ep1[2][PACKET];	/* out, in */
static __attribute__((aligned(4))) uint8_t ep2[PACKET];	/* CDC wants it, but nothing is sent */

/* What is left of the data for the current control request. */
static const uint8_t *control_data;
static uint16_t control_len;
/* Applies only after the host has got the response to SET_ADDRESS. */
static uint8_t new_address;
static uint8_t configured;

/* 115200 8N1. There is no real serial port, but the host reads back what it set. */
static uint8_t line_coding[7] = { 0x00, 0xC2, 0x01, 0x00, 0, 0, 8 };
static bool line_coding_follows;

/* Set by the interrupt and cleared by the main loop: the bytes in ep1[0]. The host
 * gets NAK until then. */
static volatile uint8_t received;
/* The other way round: the host has not fetched ep1[1] yet. */
static volatile bool sending;

static bool respond(const uint8_t *data, uint16_t len)
{
	control_data = data;
	control_len = len;
	return true;
}

static void send_control_data(void)
{
	uint8_t len = (uint8_t)(control_len < PACKET ? control_len : PACKET);

	if (len)
		memcpy(ep0, control_data, len);
	control_data += len;
	control_len -= len;
	R8_UEP0_T_LEN = len;
	/* The hardware reads the buffer: the compiler must not write it later. */
	atomic_signal_fence(memory_order_release);
	R8_UEP0_CTRL = (R8_UEP0_CTRL & ~MASK_UEP_T_RES) | UEP_T_RES_ACK;
}

static bool get_descriptor(uint8_t type, uint8_t index)
{
	switch (type << 8 | index) {
	case USB_DESCR_TYP_DEVICE << 8:
		return respond(device_descriptor, sizeof(device_descriptor));
	case USB_DESCR_TYP_CONFIG << 8:
		return respond(configuration_descriptor, sizeof(configuration_descriptor));
	case USB_DESCR_TYP_STRING << 8:
		return respond(languages, sizeof(languages));
	case USB_DESCR_TYP_STRING << 8 | 1:
		return respond(product, sizeof(product));
	}
	return false;
}

static void reset_data_endpoints(void)
{
	received = 0;
	sending = false;
	R8_UEP1_CTRL = UEP_R_RES_ACK | UEP_T_RES_NAK;
	R8_UEP2_CTRL = UEP_T_RES_NAK;
}

/* Only this direction starts again with DATA0. The other one is not affected. */
static void reset_endpoint(uint8_t address)
{
	if (address == DATA_IN) {
		sending = false;
		R8_UEP1_CTRL = (R8_UEP1_CTRL & ~(MASK_UEP_T_RES | RB_UEP_T_TOG)) | UEP_T_RES_NAK;
	} else if (address == DATA_OUT) {
		received = 0;
		R8_UEP1_CTRL = (R8_UEP1_CTRL & ~(MASK_UEP_R_RES | RB_UEP_R_TOG)) | UEP_R_RES_ACK;
	}
}

/* Prepares the response to a control request. Returns false to reject it. */
static bool handle_request(uint8_t type, uint8_t request, uint8_t value, uint8_t value_high)
{
	static const uint8_t zeros[2];

	control_len = 0;
	line_coding_follows = false;
	if ((type & USB_REQ_TYP_MASK) == USB_REQ_TYP_CLASS) {
		switch (request) {
		case CDC_SET_LINE_CODING:
			line_coding_follows = true;
			return true;
		case CDC_GET_LINE_CODING:
			return respond(line_coding, sizeof(line_coding));
		case CDC_SET_CONTROL_LINE_STATE:
		case CDC_SEND_BREAK:
			return true;
		}
		return false;
	}
	if ((type & USB_REQ_TYP_MASK) != USB_REQ_TYP_STANDARD)
		return false;
	switch (request) {
	case USB_GET_STATUS:
		return respond(zeros, 2);
	case USB_CLEAR_FEATURE:
		/* The only feature of an endpoint is that it is halted. */
		if ((type & USB_REQ_RECIP_MASK) == USB_REQ_RECIP_ENDP)
			reset_endpoint(ep0[4]);
		return true;
	case USB_SET_FEATURE:
	case USB_SET_INTERFACE:
		return true;
	case USB_SET_ADDRESS:
		new_address = value;
		return true;
	case USB_GET_DESCRIPTOR:
		return get_descriptor(value_high, value);
	case USB_GET_CONFIGURATION:
		return respond(&configured, 1);
	case USB_SET_CONFIGURATION:
		configured = value;
		reset_data_endpoints();
		return true;
	case USB_GET_INTERFACE:
		return respond(zeros, 1);
	}
	return false;
}

/* Not inlined, or it would end up in RAM with the interrupt handler. It only runs
 * while the host sets up the device. */
__attribute__((noinline))
static void on_setup(void)
{
	uint16_t wanted_len = ep0[6] | ep0[7] << 8;

	if (!handle_request(ep0[0], ep0[1], ep0[2], ep0[3])) {
		R8_UEP0_CTRL = RB_UEP_R_TOG | RB_UEP_T_TOG | UEP_R_RES_STALL | UEP_T_RES_STALL;
		return;
	}
	if (control_len > wanted_len)
		control_len = wanted_len;
	/* After a setup packet, both directions start with DATA1. */
	R8_UEP0_CTRL = RB_UEP_R_TOG | RB_UEP_T_TOG | UEP_R_RES_ACK | UEP_T_RES_NAK;
	send_control_data();
}

static void on_control_data_sent(void)
{
	if (new_address) {
		R8_USB_DEV_AD = new_address;
		new_address = 0;
	}
	R8_UEP0_CTRL = ((R8_UEP0_CTRL & ~MASK_UEP_T_RES) | UEP_T_RES_NAK) ^ RB_UEP_T_TOG;
	if (control_len)
		send_control_data();
}

static void on_bus_reset(void)
{
	R8_USB_DEV_AD = 0;
	new_address = 0;
	configured = 0;
	R8_UEP0_CTRL = UEP_R_RES_ACK | UEP_T_RES_NAK;
	reset_data_endpoints();
}

static void on_transfer(uint8_t status)
{
	uint8_t token = status & MASK_UIS_TOKEN;

	/* Checked before the endpoint, because after the boot loader has run, a setup
	 * packet can be reported with a wrong one. */
	if (token == UIS_TOKEN_SETUP) {
		on_setup();
	} else if ((status & MASK_UIS_ENDP) == 0) {
		if (token == UIS_TOKEN_IN)
			on_control_data_sent();
		else if (token == UIS_TOKEN_OUT && line_coding_follows && R8_USB_RX_LEN == sizeof(line_coding))
			memcpy(line_coding, ep0, sizeof(line_coding));
	} else if ((status & MASK_UIS_ENDP) != 1) {
		return;
	} else if (token == UIS_TOKEN_IN) {
		R8_UEP1_CTRL = ((R8_UEP1_CTRL & ~MASK_UEP_T_RES) | UEP_T_RES_NAK) ^ RB_UEP_T_TOG;
		sending = false;
	} else if (token == UIS_TOKEN_OUT && (status & RB_UIS_TOG_OK)) {
		received = R8_USB_RX_LEN;
		/* An empty packet only marks the end of a transfer. */
		R8_UEP1_CTRL = ((R8_UEP1_CTRL & ~MASK_UEP_R_RES) | (received ? UEP_R_RES_NAK : UEP_R_RES_ACK)) ^
			       RB_UEP_R_TOG;
	}
}

__INTERRUPT
__HIGH_CODE
void USB_IRQHandler(void)
{
	uint8_t flags = R8_USB_INT_FG;

	board_wake();
	if (flags & RB_UIF_TRANSFER)
		on_transfer(R8_USB_INT_ST);
	if (flags & RB_UIF_BUS_RST)
		on_bus_reset();
	R8_USB_INT_FG = flags;
}

uint8_t usb_receive(uint8_t data[PACKET])
{
	uint8_t len = received;

	if (!len)
		return 0;
	/* The fences keep the compiler from reading the buffer before the packet has
	 * arrived, or after the endpoint may receive the next one. */
	atomic_signal_fence(memory_order_acquire);
	memcpy(data, ep1[0], len);
	atomic_signal_fence(memory_order_release);
	PFIC_DisableIRQ(USB_IRQn);
	received = 0;
	R8_UEP1_CTRL = (R8_UEP1_CTRL & ~MASK_UEP_R_RES) | UEP_R_RES_ACK;
	PFIC_EnableIRQ(USB_IRQn);
	return len;
}

bool usb_sending(void)
{
	return sending;
}

void usb_send(const uint8_t *data, uint8_t len)
{
	memcpy(ep1[1], data, len);
	/* As in send_control_data. */
	atomic_signal_fence(memory_order_release);
	PFIC_DisableIRQ(USB_IRQn);
	sending = true;
	R8_UEP1_T_LEN = len;
	R8_UEP1_CTRL = (R8_UEP1_CTRL & ~MASK_UEP_T_RES) | UEP_T_RES_ACK;
	PFIC_EnableIRQ(USB_IRQn);
}

static bool is_on;

void usb_init(void)
{
	is_on = true;
	R8_USB_CTRL = 0;
	R8_UEP4_1_MOD = RB_UEP1_RX_EN | RB_UEP1_TX_EN;
	R8_UEP2_3_MOD = RB_UEP2_TX_EN;
	R8_UEP567_MOD = 0;
	R16_UEP0_DMA = (uint16_t)(uint32_t)ep0;
	R16_UEP1_DMA = (uint16_t)(uint32_t)ep1;
	R16_UEP2_DMA = (uint16_t)(uint32_t)ep2;
	on_bus_reset();
	R16_PIN_ANALOG_IE |= RB_PIN_USB_IE | RB_PIN_USB_DP_PU;
	R8_UDEV_CTRL = RB_UD_PD_DIS | RB_UD_PORT_EN;
	R8_USB_INT_FG = 0xFF;
	R8_USB_CTRL = RB_UC_DEV_PU_EN | RB_UC_INT_BUSY | RB_UC_DMA_EN;
	R8_USB_INT_EN = RB_UIE_BUS_RST | RB_UIE_TRANSFER;
	PFIC_SetPriority(USB_IRQn, 0x80);	/* below the LEDs, see leds_init */
	PFIC_EnableIRQ(USB_IRQn);
}

void usb_off(void)
{
	is_on = false;
	PFIC_DisableIRQ(USB_IRQn);
	R8_USB_CTRL = 0;
	R16_PIN_ANALOG_IE &= ~(RB_PIN_USB_IE | RB_PIN_USB_DP_PU);
}

/* A computer pulls both data lines down, more strongly than this pin is pulled up here.
 * Only for an idle bus: a packet at this moment would break the connection. */
static bool has_host(void)
{
	uint32_t enabled;
	bool is_low;

	/* The LED interrupt changes the same registers. */
	SYS_DisableAllIrq(&enabled);
	GPIOB_ModeCfg(PIN_MINUS, GPIO_ModeIN_PU);
	DelayUs(20);
	is_low = !GPIOB_ReadPortPin(PIN_MINUS);
	GPIOB_ModeCfg(PIN_MINUS, GPIO_ModeIN_Floating);
	SYS_RecoverIrq(enabled);
	return is_low;
}

void usb_poll(void)
{
	static uint32_t polled_at;
	uint32_t now = board_millis();

	if (now - polled_at < 500 || (is_on && !(R8_USB_MIS_ST & RB_UMS_SUSPEND)))
		return;
	polled_at = now;
	if (has_host() == is_on)
		return;
	if (is_on)
		usb_off();
	else
		usb_init();
}
