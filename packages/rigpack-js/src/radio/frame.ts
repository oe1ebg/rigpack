// The nominal types of what a transport may send (SPEC G3, R12; ADR 0028). A transport's `send` accepts a `SendFrame` and
// nothing else, and its `vendor` a `VendorCall`: values only the pump makes, from the bytes of a send or vendor step of the
// session core (which the gate created). The classes have a `#private` field, so no `Uint8Array`, no forged object and no
// object of another class is assignable to them; the constructors need a token that does not leave this module, and
// every value the pump issued is tracked, so a cast value is refused at run time too, before any byte reaches a port.
// A value is single use, as a `GatedFrame` that moves on the Rust side: a take removes it from the issued set, so a second
// take is refused before any byte is written, on every transport, also when the first write failed.
//
// This module is internal: the package index exports the two types and nothing that makes or opens one.

const token: unique symbol = Symbol('issued by the pump');
const frames = new WeakSet<SendFrame>();
const calls = new WeakSet<VendorCall>();
// what was taken, only to name the refusal of a second take
const taken = new WeakSet<object>();

/** The bytes of one send step of the session core. Only the pump makes one. */
export class SendFrame {
  readonly #bytes: Uint8Array;

  /** @internal */
  constructor(made: typeof token, bytes: Uint8Array) {
    if (made !== token) throw new TypeError('a SendFrame is made by the pump only');
    this.#bytes = bytes;
  }

  /** @internal */
  static bytesOf(frame: SendFrame): Uint8Array {
    return frame.#bytes;
  }
}

/** One vendor control request of a vendor step of the session core. Only the pump makes one. */
export class VendorCall {
  readonly #request: VendorRequestData;

  /** @internal */
  constructor(made: typeof token, request: VendorRequestData) {
    if (made !== token) throw new TypeError('a VendorCall is made by the pump only');
    this.#request = request;
  }

  /** @internal */
  static requestOf(call: VendorCall): VendorRequestData {
    return call.#request;
  }
}

/** The fields of a vendor step: an IN request has a `length`, an OUT request has `data`. */
export interface VendorRequestData {
  direction: 'in' | 'out';
  request: number;
  value: number;
  index: number;
  length?: number;
  data?: Uint8Array;
}

/** @internal The pump issues the frame of a send step. */
export function issueFrame(bytes: Uint8Array): SendFrame {
  const frame = new SendFrame(token, bytes);
  frames.add(frame);
  return frame;
}

/** @internal The pump issues the call of a vendor step. */
export function issueVendor(request: VendorRequestData): VendorCall {
  const call = new VendorCall(token, request);
  calls.add(call);
  return call;
}

/** @internal The bytes of a frame the pump issued, once; anything else is refused before any byte is written. */
export function takeFrame(frame: SendFrame): Uint8Array {
  if (!frames.delete(frame)) {
    throw new TypeError(taken.has(frame) ? 'refused: the frame was already taken' : 'refused: not a frame of the pump');
  }
  taken.add(frame);
  return SendFrame.bytesOf(frame);
}

/** @internal The request of a vendor call the pump issued, once; anything else is refused. */
export function takeVendor(call: VendorCall): VendorRequestData {
  if (!calls.delete(call)) {
    throw new TypeError(
      taken.has(call) ? 'refused: the vendor call was already taken' : 'refused: not a vendor call of the pump',
    );
  }
  taken.add(call);
  return VendorCall.requestOf(call);
}
