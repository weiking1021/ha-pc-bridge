# ha-pc-bridge Protocol Specification (v1)

## 1. mDNS Discovery (Always-On)

### PC Advertises
- Service type: `_pc-bridge._tcp.local.`
- Port: `<pair_http_port>` (default ephemeral or e.g. `49152`+)
- TXT records:
  - `id=<device_uuid>` (persistent UUIDv4 generated once per PC)
  - `name=<hostname_or_custom_name>`
  - `os=windows|linux|macos`
  - `ver=0.1.0`
  - `pairing=1|0` (`1` only while the Pairing screen is open and waiting)

### PC Browses
- Service type: `_home-assistant._tcp.local.`
- Used to resolve the latest LAN IP / port / `base_url` of every paired Home Assistant instance (zero hardcoded URLs needed).

---

## 2. Encrypted 4-Digit PIN Pairing Flow

1. User opens the **Pairing** screen on the PC.
   - PC generates a random 4-digit PIN (`0000`–`9999`, valid for 180 seconds, max 5 failed attempts before auto-rotating/locking).
   - PC generates an ephemeral **X25519** keypair `(pc_sk, pc_pk)` and sets mDNS TXT `pairing=1`.
2. Home Assistant discovers `_pc-bridge._tcp.local.` via `zeroconf` (or user adds **PC Bridge**).
3. In HA's Config Flow, user enters the 4-digit PIN shown on the PC.
4. HA generates its own ephemeral **X25519** keypair `(ha_sk, ha_pk)` and sends `POST http://<pc_ip>:<pair_port>/pair/init`:
   ```json
   {
     "ha_pk": "<base64 32-byte X25519 public key>",
     "ha_uuid": "<ha core uuid>",
     "ha_name": "Home",
     "ws_url": "ws://192.168.1.10:8123/api/pc_bridge/ws"
   }
   ```
5. PC computes `shared = X25519(pc_sk, ha_pk)` and derives:
   - `pair_key = HKDF-SHA256(ikm=shared, salt=pin.encode("utf-8"), info=b"ha-pc-bridge-pair-v1", len=32)`
   - PC returns `200 OK`:
     ```json
     {
       "pc_pk": "<base64 32-byte X25519 public key>",
       "challenge": "<base64 16-byte random nonce>",
       "proof": "<base64 HMAC-SHA256(pair_key, challenge)>"
     }
     ```
   *(If `pairing != 1` or expired/locked, PC returns `403` / `429`.)*
6. HA computes `shared = X25519(ha_sk, pc_pk)` and `pair_key` with the user-entered PIN, and verifies `proof == HMAC-SHA256(pair_key, challenge)`.
   - If mismatch -> HA shows `invalid_pin` error (PC counts failed attempt; after 5 failures PC invalidates PIN).
   - If match -> HA generates a permanent 32-byte `device_token` (stored in HA ConfigEntry) and encrypts the pairing credentials with **AES-256-GCM** using `pair_key`:
     - `plaintext = JSON({ "device_token": "...", "ha_uuid": "...", "ha_name": "...", "ws_url": "..." })`
     - `POST http://<pc_ip>:<pair_port>/pair/complete` with `{ "nonce": "<base64 12B>", "ciphertext": "<base64>" }`
7. PC decrypts with `pair_key`, saves the pairing to `pairings.json`, closes the pairing session (`pairing=0`), and immediately opens a WebSocket connection to `ws_url`.

---

## 3. WebSocket Channel (`/api/pc_bridge/ws`)

1. **Auth** (first frame from PC):
   ```json
   {
     "type": "auth",
     "device_id": "<device_uuid>",
     "token": "<device_token>"
   }
   ```
   HA replies `{ "type": "auth_ok", "ha_name": "Home", "ha_uuid": "..." }` or `{ "type": "auth_failed" }`.
2. **Declarative Entity Registration (`register`)**:
   ```json
   {
     "type": "register",
     "device": {
       "id": "<device_uuid>",
       "name": "My-PC",
       "manufacturer": "ha-pc-bridge",
       "model": "Windows 11",
       "sw_version": "0.1.0"
     },
     "entities": [
       {
         "key": "online",
         "platform": "binary_sensor",
         "name": "Online",
         "device_class": "connectivity",
         "entity_category": "diagnostic"
       }
     ]
   }
   ```
   Supported `platform` values:
   - `binary_sensor` (`state`: `"on"` / `"off"` or boolean)
   - `sensor` (`state`: string/number, optional `unit_of_measurement`, `device_class`, `state_class`)
   - `notify` (receives command `notify` with `{ "title": "...", "message": "...", "data": {} }`)
   - `media_player` (`state`: `"playing"|"paused"|"idle"|"off"`, `attributes`: `{ "media_title", "media_artist", "volume_level", "is_volume_muted" }`, `features`: `["play","pause","stop","next","previous","volume_set","volume_mute"]`)
   - `button` (receives command `press`)
   - `switch` (`state`: `"on"|"off"`, receives `turn_on` / `turn_off`)
   - `number` (`state`: float, `min`, `max`, `step`, receives `set_value` with `{ "value": 0.5 }`)
3. **State Update (PC -> HA)**:
   ```json
   {
     "type": "state",
     "key": "media",
     "state": "playing",
     "attributes": { "media_title": "Song", "media_artist": "Artist", "volume_level": 0.6, "is_volume_muted": false }
   }
   ```
4. **Command (HA -> PC)**:
   ```json
   {
     "type": "command",
     "key": "notify",
     "action": "send",
     "data": { "title": "Hello", "message": "World" }
   }
   ```
