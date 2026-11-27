"""Declarative number platform for PC Bridge."""

from __future__ import annotations

from typing import Any

from homeassistant.components.number import NumberEntity
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .entity import PcBridgeEntity
from .hub import PcDeviceBridge


async def async_setup_entry(
    hass: HomeAssistant, entry: ConfigEntry, async_add_entities: AddEntitiesCallback
) -> None:
    bridge: PcDeviceBridge = entry.runtime_data
    bridge.register_platform("number", async_add_entities, PcBridgeNumber)


class PcBridgeNumber(PcBridgeEntity, NumberEntity):
    """Generic number entity driven by PC JSON manifest."""

    def __init__(self, bridge: PcDeviceBridge, spec: dict[str, Any]) -> None:
        super().__init__(bridge, spec)
        if spec.get("min") is not None:
            self._attr_native_min_value = float(spec["min"])
        if spec.get("max") is not None:
            self._attr_native_max_value = float(spec["max"])
        if spec.get("step") is not None:
            self._attr_native_step = float(spec["step"])
        if spec.get("unit_of_measurement"):
            self._attr_native_unit_of_measurement = str(spec["unit_of_measurement"])

    @property
    def native_value(self) -> float | None:
        entry = self.bridge.states.get(self.entity_key)
        if entry is None or entry[0] is None:
            return None
        try:
            return float(entry[0])
        except (TypeError, ValueError):
            return None

    async def async_set_native_value(self, value: float) -> None:
        await self.bridge.send_command(self.entity_key, "set_value", {"value": value})
