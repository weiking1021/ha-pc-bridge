"""WebSocket hub and declarative entity coordinator for PC Bridge."""

from __future__ import annotations

import hmac
import logging
from typing import Any, Callable

from aiohttp import WSMsgType, web

from homeassistant.components.http import HomeAssistantView
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant, callback
from homeassistant.helpers import instance_id
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .const import CONF_DEVICE_ID, CONF_DEVICE_NAME, CONF_DEVICE_TOKEN, DOMAIN, WS_PATH

_LOGGER = logging.getLogger(__name__)


class PcDeviceBridge:
    """Manages one paired PC's WebSocket session and declarative entities."""

    def __init__(self, hass: HomeAssistant, entry: ConfigEntry) -> None:
        self.hass = hass
        self.entry = entry
        self.device_id: str = entry.data[CONF_DEVICE_ID]
        self.device_token: str = entry.data[CONF_DEVICE_TOKEN]
        self.device_info: dict[str, Any] = {
            "id": self.device_id,
            "name": entry.data.get(CONF_DEVICE_NAME, entry.title),
            "manufacturer": "ha-pc-bridge",
            "model": "PC",
            "sw_version": "0.1.0",
        }
        self.ws: web.WebSocketResponse | None = None
        self.connected = False

        # Declarative entity specs keyed by entity key
        self.specs: dict[str, dict[str, Any]] = {}
        self.active_keys: set[str] = set()
        self.states: dict[str, tuple[Any, dict[str, Any]]] = {}
        self._platform_adders: dict[str, AddEntitiesCallback] = {}
        self._entity_factory: dict[str, Callable[[PcDeviceBridge, dict[str, Any]], Any]] = {}
        self._created_keys: set[str] = set()
        self._listeners: dict[str, list[Callable[[], None]]] = {}
        self._conn_listeners: list[Callable[[], None]] = []

    def register_platform(
        self,
        platform: str,
        async_add_entities: AddEntitiesCallback,
        factory: Callable[[PcDeviceBridge, dict[str, Any]], Any],
    ) -> None:
        """Register a platform's AddEntitiesCallback and create any already-declared entities."""
        self._platform_adders[platform] = async_add_entities
        self._entity_factory[platform] = factory
        pending = [
            factory(self, spec)
            for key, spec in self.specs.items()
            if spec.get("platform") == platform and key not in self._created_keys
        ]
        if pending:
            for ent in pending:
                self._created_keys.add(ent.entity_key)
            async_add_entities(pending)

    @callback
    def add_state_listener(self, key: str, cb: Callable[[], None]) -> Callable[[], None]:
        lst = self._listeners.setdefault(key, [])
        lst.append(cb)
        return lambda: lst.remove(cb) if cb in lst else None

    @callback
    def add_connection_listener(self, cb: Callable[[], None]) -> Callable[[], None]:
        self._conn_listeners.append(cb)
        return lambda: self._conn_listeners.remove(cb) if cb in self._conn_listeners else None

    def _notify_connection(self) -> None:
        for cb in list(self._conn_listeners):
            cb()

    def _notify_key(self, key: str) -> None:
        for cb in list(self._listeners.get(key, [])):
            cb()

    async def handle_register(self, msg: dict[str, Any]) -> None:
        """Process declarative entity registration JSON from the PC."""
        dev = msg.get("device")
        if isinstance(dev, dict):
            self.device_info.update({k: v for k, v in dev.items() if v is not None})

        entities = msg.get("entities") or []
        old_active = set(self.active_keys)
        new_active: set[str] = set()
        by_platform: dict[str, list[Any]] = {}
        for spec in entities:
            if not isinstance(spec, dict):
                continue
            key = str(spec.get("key") or "").strip()
            platform = str(spec.get("platform") or "").strip()
            if not key or not platform:
                continue
            new_active.add(key)
            self.specs[key] = spec
            if key not in self._created_keys and platform in self._platform_adders:
                factory = self._entity_factory[platform]
                ent = factory(self, spec)
                self._created_keys.add(key)
                by_platform.setdefault(platform, []).append(ent)
            else:
                self._notify_key(key)

        self.active_keys = new_active
        for removed_key in old_active - new_active:
            self._notify_key(removed_key)

        for platform, ents in by_platform.items():
            self._platform_adders[platform](ents)

    @callback
    def handle_state(self, msg: dict[str, Any]) -> None:
        key = str(msg.get("key") or "").strip()
        if not key:
            return
        state = msg.get("state")
        attrs = msg.get("attributes")
        self.states[key] = (state, attrs if isinstance(attrs, dict) else {})
        self._notify_key(key)

    async def send_command(self, key: str, action: str, data: dict[str, Any] | None = None) -> None:
        if self.ws is None or self.ws.closed:
            _LOGGER.warning("Cannot send command %s.%s; PC %s is offline.", key, action, self.device_id)
            return
        await self.ws.send_json(
            {
                "type": "command",
                "key": key,
                "action": action,
                "data": data or {},
            }
        )

    async def attach_ws(self, ws: web.WebSocketResponse) -> None:
        if self.ws is not None and not self.ws.closed:
            await self.ws.close()
        self.ws = ws
        self.connected = True
        self._notify_connection()

    async def detach_ws(self, ws: web.WebSocketResponse) -> None:
        if self.ws is ws:
            self.ws = None
            self.connected = False
            self._notify_connection()


class PcBridgeHub:
    """Global registry mapping device_id -> PcDeviceBridge."""

    def __init__(self, hass: HomeAssistant) -> None:
        self.hass = hass
        self.devices: dict[str, PcDeviceBridge] = {}
        self._view_registered = False

    def ensure_view(self) -> None:
        if not self._view_registered:
            self.hass.http.register_view(PcBridgeWebsocketView(self))
            self._view_registered = True

    def add_bridge(self, bridge: PcDeviceBridge) -> None:
        self.devices[bridge.device_id] = bridge

    def remove_bridge(self, device_id: str) -> None:
        self.devices.pop(device_id, None)

    def authenticate(self, device_id: str, token: str) -> PcDeviceBridge | None:
        bridge = self.devices.get(device_id)
        if bridge is None:
            return None
        if hmac.compare_digest(bridge.device_token, token):
            return bridge
        return None


class PcBridgeWebsocketView(HomeAssistantView):
    """WebSocket endpoint (/api/pc_bridge/ws) for paired PC clients."""

    url = WS_PATH
    name = "api:pc_bridge:ws"
    requires_auth = False  # Authenticated via per-device token in first WS frame

    def __init__(self, hub: PcBridgeHub) -> None:
        self.hub = hub

    async def get(self, request: web.Request) -> web.StreamResponse:
        ws = web.WebSocketResponse(heartbeat=30.0)
        await ws.prepare(request)

        bridge: PcDeviceBridge | None = None
        try:
            first = await ws.receive_json(timeout=10.0)
            if not isinstance(first, dict) or first.get("type") != "auth":
                await ws.send_json({"type": "auth_failed", "reason": "expected_auth"})
                await ws.close()
                return ws

            device_id = str(first.get("device_id") or "")
            token = str(first.get("token") or "")
            bridge = self.hub.authenticate(device_id, token)
            if bridge is None:
                await ws.send_json({"type": "auth_failed", "reason": "invalid_token"})
                await ws.close()
                return ws

            ha_uuid = await instance_id.async_get(self.hub.hass)
            await bridge.attach_ws(ws)
            await ws.send_json(
                {
                    "type": "auth_ok",
                    "ha_name": self.hub.hass.config.location_name or "Home Assistant",
                    "ha_uuid": ha_uuid,
                }
            )

            async for msg in ws:
                if msg.type == WSMsgType.TEXT:
                    try:
                        data = msg.json()
                    except ValueError:
                        continue
                    if not isinstance(data, dict):
                        continue
                    msg_type = data.get("type")
                    if msg_type == "register":
                        await bridge.handle_register(data)
                    elif msg_type == "state":
                        bridge.handle_state(data)
                elif msg.type in (WSMsgType.ERROR, WSMsgType.CLOSE):
                    _LOGGER.debug(
                        "PC Bridge WS %s ended: type=%s data=%s exc=%s",
                        device_id,
                        msg.type,
                        msg.data,
                        ws.exception(),
                    )
                    break
        except Exception as exc:
            _LOGGER.debug("PC Bridge WebSocket closed with exception: %s", exc)
        finally:
            _LOGGER.debug(
                "PC Bridge WS %s cleanup: closed=%s close_code=%s exc=%s",
                bridge.device_id if bridge else "unauthenticated",
                ws.closed,
                ws.close_code,
                ws.exception(),
            )
            if bridge is not None:
                await bridge.detach_ws(ws)

        return ws
