/**
 * Builds minimal valid `.vrma` (`VRMC_vrm_animation`) GLB bytes whose internal glTF
 * animation name is generic (`"Clip"`), used to verify filename-derived clip naming
 * and multi-clip queue choreography.
 */
export function buildMinimalVrmaGlb(durationSec = 1.2): Uint8Array {
  const json = JSON.stringify({
    asset: { version: "2.0" },
    extensionsUsed: ["VRMC_vrm_animation"],
    extensions: {
      VRMC_vrm_animation: {
        specVersion: "1.0",
        humanoid: { humanBones: { hips: { node: 0 } } },
      },
    },
    nodes: [{ name: "Hips", translation: [0, 1, 0] }],
    buffers: [{ byteLength: 40 }],
    bufferViews: [
      { buffer: 0, byteOffset: 0, byteLength: 8 },
      { buffer: 0, byteOffset: 8, byteLength: 32 },
    ],
    accessors: [
      { bufferView: 0, componentType: 5126, count: 2, type: "SCALAR" },
      { bufferView: 1, componentType: 5126, count: 2, type: "VEC4" },
    ],
    animations: [
      {
        name: "Clip",
        samplers: [{ input: 0, output: 1, interpolation: "LINEAR" }],
        channels: [{ sampler: 0, target: { node: 0, path: "rotation" } }],
      },
    ],
  });
  const jsonPad = json + " ".repeat((4 - (json.length % 4)) % 4);
  const enc = new TextEncoder().encode(jsonPad);
  const total = 12 + 8 + enc.length + 8 + 40;
  const glb = new Uint8Array(total);
  const dv = new DataView(glb.buffer);
  dv.setUint32(0, 0x46546c67, true); // "glTF"
  dv.setUint32(4, 2, true);
  dv.setUint32(8, total, true);
  dv.setUint32(12, enc.length, true);
  dv.setUint32(16, 0x4e4f534a, true); // "JSON"
  glb.set(enc, 20);
  const binStart = 20 + enc.length;
  dv.setUint32(binStart, 40, true);
  dv.setUint32(binStart + 4, 0x004e4942, true); // "BIN\0"
  dv.setFloat32(binStart + 8, 0, true);
  dv.setFloat32(binStart + 12, durationSec, true);
  dv.setFloat32(binStart + 28, 1, true);
  dv.setFloat32(binStart + 44, 1, true);
  return glb;
}
