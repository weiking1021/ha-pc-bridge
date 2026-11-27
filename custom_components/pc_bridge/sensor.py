"""Declarative sensor platform for PC Bridge."""

from __future__ import annotations

from typing import Any

from homeassistant.components.sensor import SensorDeviceClass, SensorEntity, SensorStateClass
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .entity import PcBridgeEntity
from .hub import PcDeviceBridge


async def async_setup_entry(
    hass: HomeAssistant, entry: ConfigEntry, async_add_entities: AddEntitiesCallback
) -> None:
    bridge: PcDeviceBridge = entry.runtime_data
    bridge.register_platform("sensor", async_add_entities, PcBridgeSensor)


class PcBridgeSensor(PcBridgeEntity, SensorEntity):
    """Generic sensor driven by PC JSON manifest and state pushes."""

    def __init__(self, bridge: PcDeviceBridge, spec: dict[str, Any]) -> None:
        super().__init__(bridge, spec)
        if spec.get("unit_of_measurement"):
            self._attr_native_unit_of_measurement = str(spec["unit_of_measurement"])
        if spec.get("device_class"):
            try:
                self._attr_device_class = SensorDeviceClass(str(spec["device_class"]))
            except ValueError:
                pass
        if spec.get("state_class"):
            try:
                self._attr_state_class = SensorStateClass(str(spec["state_class"]))
            except ValueError:
                pass

    @property
    def native_value(self) -> Any:
        entry = self.bridge.states.get(self.entity_key)
        return entry[0] if entry else None

    @property
    def extra_state_attributes(self) -> dict[str, Any] | None:
        entry = self.bridge.states.get(self.entity_key)
        return entry[1] if entry else None
