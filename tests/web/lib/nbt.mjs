// Reads Minecraft's NBT, as plain objects.
import { gunzipSync } from "node:zlib";

export function readNbt(gzipped) {
  const b = gunzipSync(gzipped);
  let at = 0;
  const take = (size, read) => {
    const v = read.call(b, at);
    at += size;
    return v;
  };
  const text = () => {
    const size = take(2, b.readUInt16BE);
    at += size;
    return b.toString("utf8", at - size, at);
  };
  const array = (size) => b.subarray(at, (at += size));
  const read = {
    1: () => take(1, b.readInt8),
    2: () => take(2, b.readInt16BE),
    3: () => take(4, b.readInt32BE),
    4: () => take(8, b.readBigInt64BE),
    5: () => take(4, b.readFloatBE),
    6: () => take(8, b.readDoubleBE),
    7: () => array(read[3]()),
    8: text,
    9: () => {
      const type = read[1]();
      return Array.from({ length: read[3]() }, () => read[type]());
    },
    10: () => {
      const tag = {};
      for (let type; (type = read[1]()); ) {
        const name = text();
        tag[name] = read[type]();
      }
      return tag;
    },
  };
  const type = read[1]();
  text();
  return read[type]();
}
