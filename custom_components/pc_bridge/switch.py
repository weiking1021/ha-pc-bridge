"""Declarative switch platform for PC Bridge."""

from __future__ import annotations

from typing import Any

from homeassistant.components.switch import SwitchEntity
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .entity import PcBridgeEntity
from .hub import PcDeviceBridge


async def async_setup_entry(
    hass: HomeAssistant, entry: ConfigEntry, async_add_entities: AddEntitiesCallback
) -> None:
    bridge: PcDeviceBridge = entry.runtime_data
    bridge.register_platform("switch", async_add_entities, PcBridgeSwitch)


class PcBridgeSwitch(PcBridgeEntity, SwitchEntity):
    """Generic switch driven by PC state and turn_on/turn_off commands."""

    @property
    def is_on(self) -> bool | None:
        entry = self.bridge.states.get(self.entity_key)
        if entry is None:
            return None
        val = entry[0]
        if isinstance(val, bool):
            return val
        return str(val).lower() in ("on", "true", "1", "yes")

    async def async_turn_on(self, **kwargs: Any) -> None:
        await self.bridge.send_command(self.entity_key, "turn_on")

    async def async_turn_off(self, **kwargs: Any) -> None:
        await self.bridge.send_command(self.entity_key, "turn_off")
