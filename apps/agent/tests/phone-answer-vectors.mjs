// Makes phone-answer-vectors.json: the bytes of a sealed request and of a
// signed answer (docs/phone-approvals.md, sections 5.1 and 5.2). Written apart
// from the Rust code on purpose, so the two check each other. Every value is
// made up; no key here belongs to a real machine or phone.
//
// Run: node apps/agent/tests/phone-answer-vectors.mjs
// Every run makes new keys. Copy the new file to the phone app's repo too.
import { createCipheriv, createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { writeFileSync } from 'node:fs';

const field = (v) => {
  const bytes = typeof v === 'string' ? Buffer.from(v, 'utf8') : v;
  const len = Buffer.alloc(8);
  len.writeBigUInt64LE(BigInt(bytes.length));
  return Buffer.concat([len, bytes]);
};
const fields = (...all) => Buffer.concat(all.map(field));
const le64 = (n) => {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(BigInt(n));
  return b;
};

function vector(r) {
  const machineId = 'machine_ABC-123';
  const phoneId = 'phone_XYZ-789';
  const commandId = 'command_456';
  const expiresAtMs = 1800000000123;
  const [proposal, sealKey, nonce] = [randomBytes(32), randomBytes(32), randomBytes(12)];
  const key = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  const signedBytes = fields(
    '626labs-phone-approval-v1', machineId, phoneId, commandId, proposal,
    r.senderKind, r.senderName, r.folder, r.command, r.recipeHash,
    r.sendsOutput ? '1' : '0', le64(expiresAtMs), r.choice,
  );
  const plain = JSON.stringify({
    v: 1, machineId, machineName: 'Desk', commandId, proposalId: proposal.toString('base64'),
    senderKind: r.senderKind, senderName: r.senderName, folder: r.folder, command: r.command,
    recipeHash: r.recipeHash, recipeTitle: r.recipeTitle, sendsOutput: r.sendsOutput, expiresAtMs,
  });
  const gcm = createCipheriv('aes-256-gcm', sealKey, nonce);
  gcm.setAAD(fields('626labs-phone-sealed-v1', machineId, phoneId, commandId));
  const sealed = Buffer.concat([nonce, gcm.update(plain, 'utf8'), gcm.final(), gcm.getAuthTag()]);
  return {
    machineId, phoneId, commandId, proposalId: proposal.toString('base64'), ...r, expiresAtMs,
    approvalKey: key.publicKey.export({ format: 'der', type: 'spki' }).toString('base64'),
    signedBytes: signedBytes.toString('base64'),
    signature: sign('sha256', signedBytes, key.privateKey).toString('base64'),
    sealKey: sealKey.toString('base64'),
    nonce: nonce.toString('base64'),
    plain,
    sealed: sealed.toString('base64'),
  };
}

const folder = 'C:\\Users\\someone\\Projects\\app';
const none = { recipeHash: '', recipeTitle: '', sendsOutput: false };
const out = {
  answers: [
    vector({ senderKind: 'oauth', senderName: 'Claude', folder, command: 'git status', ...none, choice: 'once' }),
    vector({
      senderKind: 'agent', senderName: 'Build bot', folder, command: "cargo test --profile 'release'",
      recipeHash: createHash('sha256').update('a recipe').digest('hex'), recipeTitle: 'Run the tests',
      sendsOutput: true, choice: 'once',
    }),
    vector({
      senderKind: 'oauth', senderName: 'Señal 📱', folder: 'C:\\Users\\someone\\Projects\\niño',
      command: "echo 'até já 你好'", ...none, choice: 'deny',
    }),
  ],
};
writeFileSync(new URL('./phone-answer-vectors.json', import.meta.url), JSON.stringify(out, null, 2) + '\n');
