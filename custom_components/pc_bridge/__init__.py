"""PC Bridge integration for Home Assistant."""

from __future__ import annotations

import base64
import logging
from pathlib import Path
from typing import Any

import aiohttp
import voluptuous as vol

from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant, ServiceCall
from homeassistant.helpers import config_validation as cv, entity_registry as er
from homeassistant.helpers.aiohttp_client import async_get_clientsession
from homeassistant.util import slugify

from .const import CONF_DEVICE_NAME, DOMAIN, PLATFORMS
from .hub import PcBridgeHub, PcDeviceBridge

_LOGGER = logging.getLogger(__name__)
_MAX_IMAGE_BYTES = 5 * 1024 * 1024

_SEND_NOTIFICATION_SCHEMA = vol.Schema(
    {
        vol.Required("entity_id"): cv.entity_ids,
        vol.Required("message"): cv.string,
        vol.Optional("title"): cv.string,
        vol.Optional("image"): cv.string,
    }
)


async def _load_image_base64(hass: HomeAssistant, image_ref: str) -> tuple[str, str] | None:
    ref = image_ref.strip()
    if not ref:
        return None

    ext = "png"
    lower = ref.split("?", 1)[0].lower()
    if lower.endswith((".jpg", ".jpeg")):
        ext = "jpg"
    elif lower.endswith(".webp"):
        ext = "webp"
    elif lower.endswith(".gif"):
        ext = "gif"

    try:
        if ref.startswith("/local/"):
            rel = ref.removeprefix("/local/").lstrip("/")
            file_path = Path(hass.config.path("www", rel))
            if file_path.is_file() and file_path.stat().st_size <= _MAX_IMAGE_BYTES:
                raw = await hass.async_add_executor_job(file_path.read_bytes)
                return base64.b64encode(raw).decode("ascii"), ext
            return None

        url = ref
        if ref.startswith("/"):
            port = hass.http.server_port if hass.http else 8123
            url = f"http://127.0.0.1:{port}{ref}"

        session = async_get_clientsession(hass)
        async with session.get(url, timeout=aiohttp.ClientTimeout(total=10)) as resp:
            if resp.status != 200:
                _LOGGER.warning("Failed to fetch notification image %s: HTTP %s", url, resp.status)
                return None
            ct = (resp.headers.get("Content-Type") or "").lower()
            if "jpeg" in ct or "jpg" in ct:
                ext = "jpg"
            elif "webp" in ct:
                ext = "webp"
            elif "png" in ct:
                ext = "png"
            raw = await resp.content.read(_MAX_IMAGE_BYTES + 1)
            if len(raw) > _MAX_IMAGE_BYTES:
                _LOGGER.warning("Notification image exceeds 5MB limit: %s", url)
                return None
            return base64.b64encode(raw).decode("ascii"), ext
    except Exception as exc:
        _LOGGER.warning("Error loading notification image %s: %s", ref, exc)
        return None


def _ensure_services(hass: HomeAssistant, hub: PcBridgeHub) -> None:
    if hass.services.has_service(DOMAIN, "send_notification"):
        return

    async def _handle_send_notification(call: ServiceCall) -> None:
        entity_ids: list[str] = call.data["entity_id"]
        message: str = call.data["message"]
        title: str = call.data.get("title") or ""
        image: str | None = call.data.get("image")

        payload: dict[str, Any] = {"title": title, "message": message}
        if image:
            img_data = await _load_image_base64(hass, image)
            if img_data is not None:
                payload["image_base64"], payload["image_ext"] = img_data

        ent_reg = er.async_get(hass)
        for ent_id in entity_ids:
            entry = ent_reg.async_get(ent_id)
            if entry is None or entry.platform != DOMAIN:
                _LOGGER.warning("Unknown pc_bridge notify entity: %s", ent_id)
                continue
            # unique_id format: "<device_id>_<entity_key>"
            uid = entry.unique_id
            for device_id, bridge in hub.devices.items():
                prefix = f"{device_id}_"
                if uid.startswith(prefix):
                    entity_key = uid[len(prefix) :]
                    await bridge.send_command(entity_key, "send", payload)
                    break

    hass.services.async_register(
        DOMAIN,
        "send_notification",
        _handle_send_notification,
        schema=_SEND_NOTIFICATION_SCHEMA,
    )


_LEGACY_NOTIFY_SCHEMA = vol.Schema(
    {
        vol.Required("message"): cv.string,
        vol.Optional("title"): cv.string,
        vol.Optional("data"): dict,
    }
)


def _register_device_notify_service(
    hass: HomeAssistant, bridge: PcDeviceBridge, entry: ConfigEntry
) -> str:
    """Register notify.<slugify(device_name)> supporting data.image just like mobile_app."""
    raw_name = entry.data.get(CONF_DEVICE_NAME) or entry.title or bridge.device_id
    service_name = slugify(raw_name) or f"pc_bridge_{bridge.device_id[:8]}"

    async def _handle_legacy_notify(call: ServiceCall) -> None:
        message: str = call.data["message"]
        title: str = call.data.get("title") or ""
        extra: dict[str, Any] = call.data.get("data") or {}
        payload: dict[str, Any] = {"title": title, "message": message}
        image = extra.get("image") or extra.get("url")
        if isinstance(image, str) and image.strip():
            img_data = await _load_image_base64(hass, image)
            if img_data is not None:
                payload["image_base64"], payload["image_ext"] = img_data
        await bridge.send_command("notify", "send", payload)

    hass.services.async_register(
        "notify",
        service_name,
        _handle_legacy_notify,
        schema=_LEGACY_NOTIFY_SCHEMA,
    )
    return service_name


async def async_setup_entry(hass: HomeAssistant, entry: ConfigEntry) -> bool:
    """Set up PC Bridge from a config entry."""
    hub: PcBridgeHub | None = hass.data.get(DOMAIN)
    if hub is None:
        hub = PcBridgeHub(hass)
        hass.data[DOMAIN] = hub
    hub.ensure_view()
    _ensure_services(hass, hub)

    bridge = PcDeviceBridge(hass, entry)
    hub.add_bridge(bridge)
    bridge._notify_service_name = _register_device_notify_service(hass, bridge, entry)
    entry.runtime_data = bridge

    await hass.config_entries.async_forward_entry_setups(entry, PLATFORMS)
    return True


async def async_unload_entry(hass: HomeAssistant, entry: ConfigEntry) -> bool:
    """Unload a PC Bridge config entry."""
    unload_ok = await hass.config_entries.async_unload_platforms(entry, PLATFORMS)
    if unload_ok:
        hub: PcBridgeHub | None = hass.data.get(DOMAIN)
        bridge: PcDeviceBridge | None = getattr(entry, "runtime_data", None)
        notify_srv: str | None = getattr(bridge, "_notify_service_name", None) if bridge else None
        if notify_srv and hass.services.has_service("notify", notify_srv):
            hass.services.async_remove("notify", notify_srv)
        if bridge and bridge.ws and not bridge.ws.closed:
            await bridge.ws.close()
        if hub and bridge:
            hub.remove_bridge(bridge.device_id)
    return unload_ok
