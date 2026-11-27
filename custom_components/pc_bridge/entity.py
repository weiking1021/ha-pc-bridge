"""Base entity for declarative PC Bridge entities."""

from __future__ import annotations

from typing import Any

from homeassistant.const import EntityCategory
from homeassistant.helpers.device_registry import DeviceInfo
from homeassistant.helpers.entity import Entity

from .const import DOMAIN
from .hub import PcDeviceBridge

_CATEGORY_MAP = {
    "config": EntityCategory.CONFIG,
    "diagnostic": EntityCategory.DIAGNOSTIC,
}


class PcBridgeEntity(Entity):
    """Shared base entity bound to a declarative JSON spec from the PC client."""

    _attr_has_entity_name = True
    _attr_should_poll = False

    def __init__(self, bridge: PcDeviceBridge, spec: dict[str, Any]) -> None:
        self.bridge = bridge
        self.entity_key: str = str(spec["key"])
        self.spec = spec
        self._attr_unique_id = f"{bridge.device_id}_{self.entity_key}"
        custom_name = spec.get("name")
        if isinstance(custom_name, str) and custom_name.strip():
            self._attr_name = custom_name.strip()
        else:
            self._attr_translation_key = self.entity_key
        if spec.get("icon"):
            self._attr_icon = str(spec["icon"])
        if spec.get("entity_category") in _CATEGORY_MAP:
            self._attr_entity_category = _CATEGORY_MAP[spec["entity_category"]]

    @property
    def device_info(self) -> DeviceInfo:
        info = self.bridge.device_info
        return DeviceInfo(
            identifiers={(DOMAIN, self.bridge.device_id)},
            name=str(info.get("name") or self.bridge.device_id),
            manufacturer=str(info.get("manufacturer") or "ha-pc-bridge"),
            model=str(info.get("model") or "PC"),
            sw_version=str(info.get("sw_version") or "0.1.0"),
        )

    @property
    def available(self) -> bool:
        if self.entity_key == "online":
            return True
        return self.bridge.connected and (self.entity_key in self.bridge.active_keys)

    async def async_added_to_hass(self) -> None:
        self.async_on_remove(
            self.bridge.add_state_listener(self.entity_key, self.async_write_ha_state)
        )
        self.async_on_remove(
            self.bridge.add_connection_listener(self.async_write_ha_state)
        )
