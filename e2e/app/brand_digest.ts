// Single-output unkeyed BLAKE3, for matching package members to the Host's
// content-addressed skin URLs. Node's crypto does not expose BLAKE3.
const IV = [
  0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];
const PERMUTATION = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
const CHUNK_START = 1;
const CHUNK_END = 2;
const PARENT = 4;
const ROOT = 8;

type Output = { cv: number[]; block: number[]; counter: number; size: number; flags: number };

function compress({ cv, block, counter, size, flags }: Output): number[] {
  const state = [...cv, ...IV.slice(0, 4), counter, 0, size, flags];
  const rot = (x: number, n: number) => (x >>> n) | (x << (32 - n));
  const mix = (a: number, b: number, c: number, d: number, x: number, y: number) => {
    state[a] = (state[a] + state[b] + x) | 0;
    state[d] = rot(state[d] ^ state[a], 16);
    state[c] = (state[c] + state[d]) | 0;
    state[b] = rot(state[b] ^ state[c], 12);
    state[a] = (state[a] + state[b] + y) | 0;
    state[d] = rot(state[d] ^ state[a], 8);
    state[c] = (state[c] + state[d]) | 0;
    state[b] = rot(state[b] ^ state[c], 7);
  };
  for (let round = 0; round < 7; round++) {
    mix(0, 4, 8, 12, block[0], block[1]);
    mix(1, 5, 9, 13, block[2], block[3]);
    mix(2, 6, 10, 14, block[4], block[5]);
    mix(3, 7, 11, 15, block[6], block[7]);
    mix(0, 5, 10, 15, block[8], block[9]);
    mix(1, 6, 11, 12, block[10], block[11]);
    mix(2, 7, 8, 13, block[12], block[13]);
    mix(3, 4, 9, 14, block[14], block[15]);
    block = PERMUTATION.map((i) => block[i]);
  }
  return state.slice(0, 8).map((word, i) => (word ^ state[i + 8]) >>> 0);
}

function chunk(data: Buffer, counter: number): Output {
  let cv = IV;
  for (let offset = 0; ; offset += 64) {
    const input = data.subarray(offset, offset + 64);
    const padded = Buffer.alloc(64);
    input.copy(padded);
    const block = Array.from({ length: 16 }, (_, i) => padded.readUInt32LE(i * 4));
    const end = offset + 64 >= data.length;
    const flags = (offset === 0 ? CHUNK_START : 0) | (end ? CHUNK_END : 0);
    const output = { cv, block, counter, size: input.length, flags };
    if (end) return output;
    cv = compress(output);
  }
}

export function imageDigest(data: Buffer): string {
  const tree = (start: number, count: number): Output => {
    if (count === 1) return chunk(data.subarray(start * 1024, (start + 1) * 1024), start);
    const split = 2 ** Math.floor(Math.log2(count - 1));
    const block = [
      ...compress(tree(start, split)),
      ...compress(tree(start + split, count - split)),
    ];
    return { cv: IV, block, counter: 0, size: 64, flags: PARENT };
  };
  const root = tree(0, Math.max(1, Math.ceil(data.length / 1024)));
  const result = Buffer.alloc(32);
  compress({ ...root, flags: root.flags | ROOT }).forEach((word, i) => {
    result.writeUInt32LE(word, i * 4);
  });
  return result.toString("hex");
}
