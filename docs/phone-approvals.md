# Phone approvals: protocol and threat model

Status: the owner answered the open questions on 2026-12-16 (section 10). The Lab's part (sections 4 to 6) is live. The Agent's part (sections 4 to 6) shipped in 0.9.0. The phone app is built, in its own repo. The whole path passed a live test on 2026-12-17 (section 13). Each change cites a section of this file.

## 1. The result

A person can approve or deny one waiting request from a paired phone. The Agent accepts the answer only if a key inside that phone signed it, and only if the person paired that phone at the machine's own keyboard. The Lab carries messages. It cannot make an answer that the Agent accepts.

These limits do not change:

- A phone can answer `once` or `deny`. Timed approvals stay at the keyboard.
- A command that asks for admin rights stays at the keyboard.
- The approval bar in the Terminal works as before. The first answer wins, from the bar or from the phone.
- The wall stays up during employer work (ground rule 1), and a machine behind the wall sends nothing to a phone. A phone that an employer manages is never paired.

## 2. The parts

| Part | What it holds | What we trust it with |
|---|---|---|
| Agent | The request, the list of paired phones | Everything. It makes the final check. |
| Terminal | The approval bar, the shell | To show the request and run the approved text |
| Phone app | Two private keys in the Android Keystore | To show the request truthfully and to sign |
| Lab | A record of each phone, messages in transit | To deliver messages. Not to decide. |
| Connectors, agent keys | Nothing | To ask. Never to approve. |
| Push service | A wake-up signal | Nothing. The signal holds no text. |

## 3. Keys

The phone makes two P-256 keys. Each has one job.

1. **The approval key** signs answers. Android asks for a fingerprint for each use. The Agent trusts this key only.
2. **The Lab key** signs the phone's calls to the Lab, such as "what is waiting?". It needs no fingerprint, because the app calls often. The Agent never accepts it for an answer.

One key cannot do both jobs. A key that needs a fingerprint for each use cannot poll, and a key that needs none cannot approve.

Settings for the approval key:

| Setting | Value | Why |
|---|---|---|
| Curve | P-256, ECDSA with SHA-256 | It is the only elliptic curve that the Android docs list for StrongBox |
| Storage | StrongBox. If Android throws `StrongBoxUnavailableException`, the normal hardware Keystore | The app shows which one it used |
| `setUserAuthenticationParameters` | `0`, `AUTH_BIOMETRIC_STRONG` | `0` means authentication for every use. A PIN is not accepted. |
| `setInvalidatedByBiometricEnrollment` | `true` (the default) | A new fingerprint on the phone destroys the key. The person must pair again. |
| How it signs | `BiometricPrompt` with a `CryptoObject` that holds the `Signature` | The fingerprint unlocks that one signature, not a time window |

The private keys cannot leave the phone and are not in any backup.

## 4. Pairing

A person pairs each phone with each machine once. Pairing happens at the keyboard, in the Agent's Phones view.

```mermaid
sequenceDiagram
    participant A as Agent (screen)
    participant P as Phone
    participant L as Lab
    A->>P: QR code: machine id, secret s, commitment SHA-256(r)
    P->>L: public keys, phone name, MAC made with s
    L->>A: the same bytes
    Note over A: Check the MAC. Keep the first valid phone, refuse others.
    A->>L: r
    L->>P: r
    Note over P: Check r against the commitment
    Note over A,P: Both show the same 6 digits
    A->>A: The person confirms the match at the keyboard
```

1. The person clicks Add a phone. The Agent makes two random values of 32 bytes, `s` and `r`. It keeps them in memory only. The QR code lasts 2 minutes and works once.
2. The phone scans the QR code and makes its keys. It sends its public keys and its name through the Lab, with `HMAC-SHA-256` over all of them and the machine id. The MAC key comes from `s`.
3. The Agent checks the MAC. The Lab never sees `s`, so the Lab cannot put its own key in place of the phone's key.
4. The Agent then releases `r`. The phone checks it against the commitment from the QR code.
5. Both screens show 6 digits made from `r`, the machine id and the keys. The person compares them and confirms at the keyboard.
6. The Agent writes the phone to `phones.json`: an id, a name, the two public keys and the date. No secret goes in that file.

**Why the MAC.** The 6 digits alone are not enough. If the Lab knew the value that the digits come from, it could try about a million keys until one gave the same digits. That takes seconds.

**Why the digits too.** The QR code is on a screen, so a camera or a shared screen can see it. Someone with a photo of the QR code and control of the Lab could send their own key first. The digits would then differ. The commitment stops that person from searching for a key with matching digits.

**Rules.**
- Only the Phones view can add a phone. Nothing from the Lab can.
- The Lab keeps its own record of the phone, approved by the owner in the dashboard, as for a machine. That record lets the phone call the Lab. It gives no power over an Agent.
- The seal key for section 5 comes from `s` through HKDF, with its own label. The Agent keeps it in Windows Credential Manager and the phone keeps it in the Keystore.

### 4.1 The pairing bytes

`LP(x)` is the length of `x` as an unsigned 64-bit little-endian integer, then `x`. Text is UTF-8. A public key is SubjectPublicKeyInfo in DER, P-256, 91 bytes. "base64" has padding; "base64url" has none.

| Value | Bytes |
|---|---|
| QR text | `626labs-pair:1:<machine id>:<s, base64url>:<SHA-256(r), base64url>` |
| Body `P` | `LP("626labs-phone-pair-offer-v1") LP(machine id) LP(phone id) LP(name) LP(approval key) LP(Lab key)` |
| MAC key | HKDF-SHA-256, key `s`, salt `626labs-phone-pairing-v1`, info `LP("mac") LP(machine id)`, 32 bytes |
| Seal key | the same, info `LP("seal") LP(machine id) LP(phone id)`, 32 bytes |
| Offer, phone to Agent | base64 of `P`, then `HMAC-SHA-256(MAC key, P)` |
| Reveal, Agent to phone | base64 of `r` |
| Digits | the first 8 bytes of `SHA-256(LP("626labs-phone-pair-digits-v1") LP(r) LP(P))` as a big-endian integer, modulo 1,000,000, with leading zeros |

The Agent reads an offer in this order: the MAC in constant time, then exactly 6 fields with no bytes left over. The machine id must be its own. The phone id must be the one that the Lab stamped. The two keys must differ, and each must be a point on the curve in its one canonical form. The name has 1 to 60 characters, with no control characters and no hidden ones. The Agent passes over an offer that fails any of these and keeps waiting.

`apps/agent/tests/phone-vectors.json` holds test values. A Node script beside it makes them and shares no code with the Agent. The phone app must pass the same file.

## 5. From a request to an answer

1. A request arrives, and every check that runs today runs first: the sender, the policy, the folder, the command text. A refused request never reaches a phone.
2. If the request needs a person, the Agent shows the approval bar as today. It also makes a **proposal id**: 32 new random bytes. It is never reused.
3. If phones are paired and the request does not ask for admin rights, the Agent sends one sealed copy for each phone to the Lab (section 5.1). The Lab sends the phone a push that says only that something waits.
4. The phone opens the copy and shows it. The person taps Approve once or Deny, then uses the fingerprint.
5. The phone sends the proposal id, the choice and the signature to the Lab. The Lab checks that the phone is enrolled and passes them on.
6. The Agent checks the answer (section 5.3). If it is good, the command runs in the tab that is already open.

The wait stays 70 seconds from receipt, because the Lab's lease is 90 seconds. The Agent asks the Lab for phone answers every 3 seconds, and only while a request waits. Nothing listens on a port.

### 5.1 The sealed copy

Today the Agent never tells the Lab which folder a request resolved to, or the text of a recipe. The phone must show both. So the Agent encrypts the copy with AES-256-GCM, with the seal key from pairing and a new random nonce. The machine id, the phone id and the command id are the associated data. The Lab stores the copy until the request expires, and cannot read it.

The sealed copy is base64 of the nonce (12 bytes), then the AES-256-GCM output with its tag of 16 bytes at the end. The associated data is `LP("626labs-phone-sealed-v1") LP(machine id) LP(phone id) LP(command id)`, with `LP` from section 4.1. Inside is one JSON object:

| Field | Value |
|---|---|
| `v` | `1`. The phone refuses another number. |
| `machineId`, `commandId`, `senderKind`, `senderName`, `folder`, `command`, `recipeHash`, `sendsOutput`, `expiresAtMs` | as in section 5.2. `sendsOutput` is true or false. |
| `proposalId` | base64 of the 32 bytes |
| `machineName`, `recipeTitle` | to show only. They are not signed. |

The Agent sends the same sealed copy again if the Lab did not answer, 3 times at most. A new copy would clear an answer.

### 5.2 The signed bytes

Each field is an unsigned 64-bit little-endian length, then the bytes of the field. `timed.rs` uses the same encoding. Text is UTF-8. The order is fixed:

| # | Field | Value |
|---|---|---|
| 1 | Domain tag | `626labs-phone-approval-v1` |
| 2 | Machine id | from `machine.json` |
| 3 | Phone id | from `phones.json` |
| 4 | Command id | the Lab's id |
| 5 | Proposal id | the 32 random bytes |
| 6 | Sender kind | as the Lab stamped it |
| 7 | Sender name | as shown |
| 8 | Folder | the resolved folder, the same string the Terminal gets |
| 9 | Command | the exact text that will run. For a recipe, the text with its values filled in. |
| 10 | Recipe hash | 64 hex characters, or empty for a command |
| 11 | Sends output | `1` if the recipe returns its output to the Lab, else `0` |
| 12 | Expiry | `expiresAtMs`, an 8-byte little-endian integer |
| 13 | Choice | `once` or `deny` |

The phone builds these bytes from the fields that it shows. It never signs bytes that someone else built.

The signature is ECDSA with SHA-256 in DER, the form that Android gives.

Both repos keep the same test vectors: one for a command, one for a recipe, one with non-ASCII text. They are in `apps/agent/tests/phone-answer-vectors.json`, with the sealed copies. A Node script beside the file makes them and shares no code with the Agent.

### 5.3 The check in the Agent

The Agent builds the bytes again from its own copy of the request in memory. It never reads a field from the answer, except the proposal id, the phone id, the choice and the signature. It accepts the answer only if all of these are true:

1. The proposal id is the one that waits now, and no answer was accepted for it.
2. The phone id is in `phones.json` and is not suspended.
3. The choice is `once` or `deny`.
4. The request does not ask for admin rights. The Agent checks this again here.
5. The deadline has not passed, by the Agent's own clock. The phone's clock does not matter.
6. The ECDSA signature is valid for that phone's approval key.

After 5 bad answers for one request, the Agent ignores phone answers for it. The bar still works. The same answer, read again, counts once.

A good answer goes into the same slot as the answer from the bar, and the first one wins. The Agent then sends the Terminal a `PhoneDecision`, and for `once` a `RunApproved` after it. The Terminal runs nothing on the `PhoneDecision` alone. If the person presses Deny in the same moment that a phone approves, the Terminal runs nothing, but the reply to the sender can say that it started.

A good answer ends the wait in the bar and on every other phone. The history says where the answer came from, for example "Approved on your phone".

### 5.4 What the phone shows

- The machine, the sender, the folder and the whole command, as plain text in a fixed-width font. Nothing is cut with "...".
- Approve stays off until the end of the command was on the screen.
- A line that says when the output goes back to the Lab.
- The time that is left.

The command must not hold control characters, invisible characters or characters that change the direction of text. The Agent refuses them before it asks anyone (since 0.7.1), and the phone must not show an Approve button for them.

The app hides other apps' overlays while the screen is open, and ignores taps that come through an overlay.

## 6. Removing a phone

| Where | What happens | When it works |
|---|---|---|
| Agent, Phones view | The pin and its seal key are deleted | At once, also with no network |
| Dashboard | The Lab refuses the phone, and tells each Agent to suspend it | At the Lab at once. At an Agent the next time it connects. |
| Phone | The app deletes its keys | At once, on that phone |

An Agent obeys a suspend from the Lab, because it can only take power away. It never obeys an "unsuspend" from the Lab. The person must pair the phone again at the keyboard.

If a phone is lost: revoke it in the dashboard first, then remove it in each Agent.

## 7. Who can do what

| Attacker | Can do | Cannot do |
|---|---|---|
| A connector, an OAuth grant or an agent key | Ask for a command, inside the limit of 3 prompts a minute for each sender kind | Approve, pair a phone, or read a sealed copy |
| The Lab, fully compromised | Send false requests with a false sender name. Drop, delay or repeat messages. Suspend phones. See which machine, when, and the choice. | Approve. Change the command after the person saw it. Pair a phone. Read the folder or the recipe text in a sealed copy. |
| The push service | See that a message came, and when | Read or approve a request |
| A thief with a locked phone | Nothing | Sign without the fingerprint |
| A thief with the phone and its PIN | Add their own fingerprint, which destroys the key | Sign with the PIN |
| A bad app on the phone, no root | Try to cover the screen | Use the keys, or read the copy |
| A phone with root malware, or a false version of our app | Show one command and ask for a fingerprint for another. **This can lead to a false approval.** | Sign with no fingerprint, or copy the key out |
| A person who saw the QR code | Nothing by themselves, after 2 minutes or after the first use | Pair without the digits matching |
| Malware in the owner's Windows account | Everything that the owner can do there. It does not need an approval. | (Out of scope, as today) |

### Why replay fails

- The same answer again: the proposal id was used (5.3, check 1).
- An old answer for a new request: each request has a new proposal id, and the Agent made it.
- An answer from one machine at another: the machine id is in the signed bytes.
- A Lab signature or a pairing message as an answer: the domain tag differs.

## 8. What remains a risk

1. **The person approves without reading.** A signature proves that the person touched the sensor. It does not prove that they read the command. The once-only rule keeps the cost to one run.
2. **The Lab can lie about who asks.** The sender name comes from the Lab, today as well. Judge a request by its command and folder, not by its sender name.
3. **A phone with root malware.** We accept this in the first version. The limits in section 1 keep the cost down.
4. **The admin check is a text check.** It looks for words such as `runas` and `sudo`. A person who wants to hide a request for admin rights can write it in another way. It is a help, not a wall. Windows still asks for permission on its own screen at the machine, unless the Agent already runs as administrator.
5. **A photo of the QR code can cost privacy.** The seal key comes from `s` alone. Someone with a photo of the QR code and control of the Lab could read the sealed copies for that phone: the folder and the command. They could not approve anything. To end it, remove the phone and pair it again.

## 9. Not in the first version

- **Key attestation.** It could prove to the Agent that the key is in secure hardware. The person pairs their own phone in their own hand, so the gain is small. The cost is a list of Google root certificates that changes over time.
- **Android Protected Confirmation.** It would let secure hardware show the command, which would close risk 3. The docs that we read describe it but do not say which current phones support it.
- **More than one command in one approval, timed approvals, an iPhone app.**

## 10. Decisions

The owner decided these on 2026-12-16:

| # | Decision | Reason |
|---|---|---|
| 1 | The copy that goes to the phone is encrypted. The Lab cannot read the folder or the recipe text. | Pairing already gives both sides a shared secret, so it costs little. |
| 2 | A revoke in the dashboard suspends the phone at each Agent. Only a new pairing at the keyboard gives the access back. | It helps when the phone is lost and the machine is far away. |
| 3 | Google's push service wakes the phone. The push holds no text. | Without a push, the person must have the app open inside the 70 seconds. |
| 4 | The first version has no key attestation. | The gain is small when the person pairs their own phone (section 9). |

## 11. What this changes in the build plan

The plan's items 7 to 10 were written before this file. They need these changes:

- **Item 7 (Lab: phones).** The phone needs two keys. The pending list returns sealed copies, not folders and commands. The Lab needs a signed call for the Agent to send them, and a relay for the pairing messages.
- **Item 8 (Lab: relay).** The relay carries the proposal id, the phone id, the choice and the signature. It does not carry the signed bytes, because the Agent builds them itself.
- **Item 9 (Agent).** The proposal id must be new random bytes, not the Lab's command id.
- **Item 9 also needs a Terminal change.** Before that change, the Terminal ran a proposed command only after someone decided in its own bar. The new pipe message `PhoneDecision` says that the Agent accepted a phone answer.
- **Item 10 (phone app).** The screen rules are in section 5.4.

## 12. Sources

Read on 2026-12-16:

- [Android Keystore](https://developer.android.com/privacy-and-security/keystore): the StrongBox algorithms ("ECDSA, ECDH P-256") and `StrongBoxUnavailableException`.
- [KeyGenParameterSpec.Builder](https://developer.android.com/reference/android/security/keystore/KeyGenParameterSpec.Builder): per-use authentication, and what a new fingerprint does to a key.
- [Biometric authentication](https://developer.android.com/identity/sign-in/biometric-auth): `CryptoObject` and the supported types.
- [Key attestation](https://developer.android.com/privacy-and-security/security-key-attestation): what it proves, and the list of roots.

Checked in item 10:

- The release build sets `FLAG_SECURE` and hides other apps' overlay windows. Both flags showed in the window state of an emulator and of the owner's phone. The app also drops a touch that comes through another window.
- The approval key signs only after a fingerprint. A test on an emulator's real Keystore proves it, and each answer in the live test needed one.

Not checked: if the approval key on the owner's phone is in StrongBox. The app asks for StrongBox first and falls back without it.

## 13. The live test

Run on 2026-12-17 by the owner: one Android 17 phone, the live Lab, and Agent 0.9.0 on one Windows machine. A session sent 5 harmless commands through the Lab.

| Step | Result |
|---|---|
| Connect and pair | The digits matched. The Agent listed the phone as active. |
| Approve once | The command ran 14 s after it was sent. The Lab's record said that a phone approved it. |
| Deny | Nothing ran. The Lab's record said that a phone denied it. |
| No answer | The request ended after 70 s. Nothing ran. It went to the Missed list. |
| Wake | The push reached a locked phone. The notification showed no command and no folder. The approval took 10 s. |
| Revoke in the dashboard | The Agent suspended the phone 3 s before the next command came. That command got no phone answer. The phone said that it was disconnected. |

Not tested live:

- A new fingerprint on the phone (tested on an emulator: every pairing ends, and the app says why).
- An answer at the bar and on a phone in the same moment (section 5).
- A second machine paired with the same phone.
