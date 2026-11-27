"""Declarative binary_sensor platform for PC Bridge."""

from __future__ import annotations

from typing import Any

from homeassistant.components.binary_sensor import BinarySensorDeviceClass, BinarySensorEntity
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .entity import PcBridgeEntity
from .hub import PcDeviceBridge


async def async_setup_entry(
    hass: HomeAssistant, entry: ConfigEntry, async_add_entities: AddEntitiesCallback
) -> None:
    bridge: PcDeviceBridge = entry.runtime_data
    bridge.register_platform("binary_sensor", async_add_entities, PcBridgeBinarySensor)


class PcBridgeBinarySensor(PcBridgeEntity, BinarySensorEntity):
    """Generic binary_sensor driven by PC JSON manifest and state pushes."""

    def __init__(self, bridge: PcDeviceBridge, spec: dict[str, Any]) -> None:
        super().__init__(bridge, spec)
        dc = spec.get("device_class")
        if dc:
            try:
                self._attr_device_class = BinarySensorDeviceClass(str(dc))
            except ValueError:
                pass

    @property
    def is_on(self) -> bool | None:
        if self.entity_key == "online":
            return self.bridge.connected
        entry = self.bridge.states.get(self.entity_key)
        if entry is None:
            return None
        val = entry[0]
        if isinstance(val, bool):
            return val
        if isinstance(val, str):
            return val.lower() in ("on", "true", "1", "yes", "locked")
        return bool(val)

    @property
    def extra_state_attributes(self) -> dict[str, Any] | None:
        entry = self.bridge.states.get(self.entity_key)
        return entry[1] if entry else None
