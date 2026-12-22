/* The registers of the Bluetooth radio, as far as they are known. WCH does not
 * document them. The names follow, where it has one, iSLER.h from
 * https://github.com/cnlohr/ch32fun (MIT, see NOTICE). */
#ifndef RADIO_REGISTERS_H
#define RADIO_REGISTERS_H

#include <stdint.h>

#define REGISTER(base, number) (((volatile uint32_t *)(base))[number])

/* Baseband: the digital part, which handles single packets. */
#define BB(number) REGISTER(0x4000C100, number)
#define BB_CONTROL BB(0)
#define BB_CHANNEL 0x7Fu
#define BB_MODE 0x180u
#define BB_MODE_OFF 0x80u
#define BB_MODE_ON 0x100u
#define BB_PHY 0x3000u
#define BB_PHY_1M 0x1000u
#define BB_START_TX 0x800000u
#define BB_CRC_INIT BB(1)
#define BB_ACCESS_ADDRESS BB(2)
#define BB_TX BB(11)
#define BB_TX_HOLD 3u		/* sending waits, because the packet is not ready */
#define BB_TX_HOLD_ON 1u
#define BB_RSSI BB(12)
#define BB_RSSI_SHIFT 15
#define BB_STATUS BB(14)
#define BB_RECEIVING 0x40u	/* an access address was found */
#define BB_CRC_ERROR 0x20u

/* Link layer: controls the baseband and has several timers that count down. */
#define LL(number) REGISTER(0x4000C200, number)
#define LL_COMMAND LL(0)
#define LL_RX 1u
#define LL_TX 2u
#define LL_ACTIVE (LL_RX | LL_TX)
#define LL_STOP 8u
#define LL_SWITCHING LL(1)
#define LL_AUTO 1u		/* receive after sending and send after receiving */
#define LL_STATUS LL(2)		/* cleared by writing ones */
#define LL_INTERRUPTS LL(3)
#define LL_TX_DONE 0x9u		/* a bit for replies and one for first packets */
#define LL_RX_DONE 0x6u
#define LL_ALARM_DONE 0x2000u
#define LL_CLOCK_DONE 0x4000u
#define LL_MODE LL(20)
#define LL_MODE_RUNNING 7u
#define LL_MODE_OFF 0x80u
#define LL_MODE_RX 0xD9u
#define LL_MODE_TX 0xDAu
#define LL_MODE_TUNE 0xDDu
#define LL_ALARM LL(25)
#define LL_CLOCK LL(26)
#define LL_TX_BUFFER LL(28)
#define LL_RX_BUFFER LL(29)

/* RF front end: the analog part. */
#define RF(number) REGISTER(0x4000D000, number)
#define RF_POWER RF(2)
#define RF_POWER_ON 0x330000u
#define RF_POWER_TIMERS 0x10000u	/* the part that the link layer's timers need */
#define RF_SYNTHESIZER RF(11)
#define RF_MANUAL_FREQUENCY 2u	/* instead of the one for BB_CHANNEL */

/* In radio_setup.c, for radio_init. */
void radio_load_registers(void);
void radio_calibrate(void);

#endif
