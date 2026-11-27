"""Declarative button platform for PC Bridge."""

from __future__ import annotations

from homeassistant.components.button import ButtonEntity
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .entity import PcBridgeEntity
from .hub import PcDeviceBridge


async def async_setup_entry(
    hass: HomeAssistant, entry: ConfigEntry, async_add_entities: AddEntitiesCallback
) -> None:
    bridge: PcDeviceBridge = entry.runtime_data
    bridge.register_platform("button", async_add_entities, PcBridgeButton)


class PcBridgeButton(PcBridgeEntity, ButtonEntity):
    """Generic button sending press command to the PC."""

    async def async_press(self) -> None:
        await self.bridge.send_command(self.entity_key, "press")
