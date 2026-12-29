import { expect, test } from "bun:test";
import { BadgeClient } from "../src/protocol.ts";
import { Simulator } from "../src/simulator.ts";
import { Bluetooth } from "../src/transports.ts";

/** Offers a simulated badge over Web Bluetooth, with only the methods that Bluefy has. */
function installBluefy(): void {
  const simulator = new Simulator();
  const answers = Object.assign(new EventTarget(), {
    value: new DataView<ArrayBufferLike>(new ArrayBuffer(0)),
    startNotifications: async () => {},
  });
  simulator.onPacket = ({ buffer, byteOffset, byteLength }) => {
    answers.value = new DataView(buffer, byteOffset, byteLength);
    answers.dispatchEvent(new Event("characteristicvaluechanged"));
  };
  const requests = { writeValue: (packet: Uint8Array<ArrayBuffer>) => simulator.send(packet) };
  const service = {
    getCharacteristic: async (uuid: string) => (uuid.startsWith("9bfc0002") ? requests : answers),
  };
  const gatt = { connect: async () => ({ getPrimaryService: async () => service }), disconnect: () => {} };
  const device = Object.assign(new EventTarget(), { gatt });
  Object.defineProperty(navigator, "bluetooth", { value: { requestDevice: async () => device } });
}

test("the badge answers in Bluefy, which cannot choose the type of a write", async () => {
  installBluefy();
  const transport = await Bluetooth.choose(() => {});
  if (!transport) throw new Error("No badge chosen");
  expect((await new BadgeClient(transport).hello()).percent).toBeGreaterThan(0);
});
