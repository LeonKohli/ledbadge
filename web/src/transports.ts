import type { Transport } from "./protocol.ts";

const none = (): void => {};

/** The ids in firmware/board/usb.c. */
const USB_IDS = { usbVendorId: 0x0416, usbProductId: 0x5020 };

/** As in ble/src. The base of the UUIDs is random; `n` is 1 for the service, 2 for requests and 3 for answers. */
const uuid = (n: number): string => `9bfc000${n}-ef32-4d55-ae7b-73b33a9f318e`;

/** Null if the user closed the browser's device list. The error is the same when Bluetooth is off or not allowed. */
async function nullIfCancelled<T>(choice: Promise<T>): Promise<T | null> {
  try {
    return await choice;
  } catch (error) {
    if (error instanceof DOMException && error.name === "NotFoundError") return null;
    throw error;
  }
}

/** The badge as a serial port. */
export class Usb implements Transport {
  readonly window = 4;
  onPacket: (packet: Uint8Array) => void = none;
  onClose: () => void = none;
  #port: SerialPort;
  #reader: ReadableStreamDefaultReader<Uint8Array>;
  #writer: WritableStreamDefaultWriter<Uint8Array>;

  private constructor(
    port: SerialPort,
    reader: ReadableStreamDefaultReader<Uint8Array>,
    writer: WritableStreamDefaultWriter<Uint8Array>,
  ) {
    this.#port = port;
    this.#reader = reader;
    this.#writer = writer;
    void this.#receive();
  }

  static async choose(): Promise<Usb | null> {
    const port = await nullIfCancelled(navigator.serial.requestPort({ filters: [USB_IDS] }));
    return port && Usb.#open(port);
  }

  /** Opens a badge that the user chose before, if one is plugged in and not open yet. */
  static async known(): Promise<Usb | null> {
    const ports = await navigator.serial.getPorts();
    const port = ports.find((p) => p.getInfo().usbProductId === USB_IDS.usbProductId && !p.readable);
    return port ? Usb.#open(port) : null;
  }

  static async #open(port: SerialPort): Promise<Usb> {
    // USB has no baud rate, but the browser requires one.
    await port.open({ baudRate: 115200 });
    if (!port.readable || !port.writable) throw new Error("The USB connection could not be opened");
    return new Usb(port, port.readable.getReader(), port.writable.getWriter());
  }

  /** Cuts the incoming bytes into packets until the port closes. */
  async #receive(): Promise<void> {
    let bytes = new Uint8Array();
    try {
      for (;;) {
        const { value, done } = await this.#reader.read();
        if (done) break;
        bytes = Uint8Array.of(...bytes, ...value);
        // The first byte of a packet counts the bytes after it.
        for (let size = (bytes[0] ?? 0) + 1; bytes.length >= size; size = (bytes[0] ?? 0) + 1) {
          this.onPacket(bytes.slice(0, size));
          bytes = bytes.slice(size);
        }
      }
    } catch {
      // The cable was unplugged.
    }
    this.#reader.releaseLock();
    await this.#writer.abort(new Error("The connection was lost")).catch(none);
    this.#writer.releaseLock();
    await this.#port.close().catch(none);
    this.onClose();
  }

  async send(packet: Uint8Array<ArrayBuffer>): Promise<void> {
    await this.#writer.write(packet);
  }

  close(): void {
    // Ends the loop in `#receive`, which closes the port.
    void this.#reader.cancel().catch(none);
  }
}

export class Bluetooth implements Transport {
  readonly window = 4;
  onPacket: (packet: Uint8Array) => void = none;
  onClose: () => void = none;
  #device: BluetoothDevice;
  #requests: BluetoothRemoteGATTCharacteristic;
  /** Web Bluetooth refuses a write while another one is running. */
  #lastWrite: Promise<void> = Promise.resolve();
  /** How often each device was opened. */
  static #openCounts = new WeakMap<BluetoothDevice, number>();
  /** The count when this link was opened. */
  #openCount: number;

  private constructor(
    device: BluetoothDevice,
    requests: BluetoothRemoteGATTCharacteristic,
    answers: BluetoothRemoteGATTCharacteristic,
    openCount: number,
  ) {
    this.#device = device;
    this.#requests = requests;
    this.#openCount = openCount;
    answers.addEventListener("characteristicvaluechanged", () => {
      const { value } = answers;
      if (value) this.onPacket(new Uint8Array(value.buffer, value.byteOffset, value.byteLength));
    });
    device.addEventListener("gattserverdisconnected", () => this.onClose(), { once: true });
  }

  /** Calls `onChosen` before it connects, which can take a while with a new badge. */
  static async choose(onChosen: () => void): Promise<Bluetooth | null> {
    const device = await nullIfCancelled(
      navigator.bluetooth.requestDevice({ filters: [{ services: [uuid(1)] }] }),
    );
    if (!device) return null;
    onChosen();
    return Bluetooth.#open(device);
  }

  reopen(): Promise<Bluetooth> {
    return Bluetooth.#open(this.#device);
  }

  static async #open(device: BluetoothDevice): Promise<Bluetooth> {
    if (!device.gatt) throw new Error("This device does not accept connections");
    const openCount = (Bluetooth.#openCounts.get(device) ?? 0) + 1;
    Bluetooth.#openCounts.set(device, openCount);
    try {
      const server = await device.gatt.connect();
      const service = await server.getPrimaryService(uuid(1));
      const requests = await service.getCharacteristic(uuid(2));
      const answers = await service.getCharacteristic(uuid(3));
      // The badge refuses this without encryption. The system then pairs with it.
      await answers.startNotifications();
      return new Bluetooth(device, requests, answers, openCount);
    } catch (error) {
      // A badge that stays connected cannot be found again. A newer attempt goes on.
      if (Bluetooth.#openCounts.get(device) === openCount) device.gatt.disconnect();
      throw error;
    }
  }

  send(packet: Uint8Array<ArrayBuffer>): Promise<void> {
    // Bluefy on iOS has only the older method, https://github.com/tomquist/hmjs/blob/main/CHANGELOG.md
    const method = this.#requests.writeValueWithoutResponse ?? this.#requests.writeValue;
    const write = this.#lastWrite.then(() => method.call(this.#requests, packet));
    this.#lastWrite = write.catch(none);
    return write;
  }

  close(): void {
    // The browser has one connection per device. If the device was opened again
    // since, disconnecting here would cut off the newer link.
    if (Bluetooth.#openCounts.get(this.#device) === this.#openCount) this.#device.gatt?.disconnect();
  }
}
