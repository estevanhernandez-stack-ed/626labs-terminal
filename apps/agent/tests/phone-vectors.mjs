// Makes phone-vectors.json: the bytes that the Agent and the phone app must
// agree on (docs/phone-approvals.md, sections 4.1 and 5.2). Written apart from
// the Rust code on purpose, so the two check each other. Every value is made
// up; no key here belongs to a real machine or phone.
//
// Run: node apps/agent/tests/phone-vectors.mjs
// Every run makes new keys. Copy the new file to the phone app's repo too.
import { createHash, createHmac, generateKeyPairSync, hkdfSync, randomBytes } from 'node:crypto';
import { writeFileSync } from 'node:fs';

const field = (v) => {
  const bytes = typeof v === 'string' ? Buffer.from(v, 'utf8') : v;
  const len = Buffer.alloc(8);
  len.writeBigUInt64LE(BigInt(bytes.length));
  return Buffer.concat([len, bytes]);
};
const fields = (...all) => Buffer.concat(all.map(field));
const sha256 = (b) => createHash('sha256').update(b).digest();
const spki = () =>
  generateKeyPairSync('ec', { namedCurve: 'P-256' }).publicKey.export({ format: 'der', type: 'spki' });

const derive = (s, ...info) =>
  Buffer.from(hkdfSync('sha256', s, Buffer.from('626labs-phone-pairing-v1'), fields(...info), 32));

function pairing(name) {
  const machineId = 'machine_ABC-123';
  const phoneId = 'phone_XYZ-789';
  const [s, r, approvalKey, labKey] = [randomBytes(32), randomBytes(32), spki(), spki()];
  const body = fields('626labs-phone-pair-offer-v1', machineId, phoneId, name, approvalKey, labKey);
  const mac = createHmac('sha256', derive(s, 'mac', machineId)).update(body).digest();
  const digits = sha256(fields('626labs-phone-pair-digits-v1', r, body)).readBigUInt64BE(0) % 1000000n;
  return {
    machineId,
    phoneId,
    name,
    s: s.toString('base64'),
    r: r.toString('base64'),
    approvalKey: approvalKey.toString('base64'),
    labKey: labKey.toString('base64'),
    qr: `626labs-pair:1:${machineId}:${s.toString('base64url')}:${sha256(r).toString('base64url')}`,
    offer: Buffer.concat([body, mac]).toString('base64'),
    digits: String(digits).padStart(6, '0'),
    sealKey: derive(s, 'seal', machineId, phoneId).toString('base64'),
  };
}

const out = { pairing: [pairing('Fold'), pairing('Teléfono de prueba 📱')] };
writeFileSync(new URL('./phone-vectors.json', import.meta.url), JSON.stringify(out, null, 2) + '\n');
