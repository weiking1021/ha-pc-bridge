"""Declarative notify platform for PC Bridge."""

from __future__ import annotations

from typing import Any

from homeassistant.components.notify import NotifyEntity
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .entity import PcBridgeEntity
from .hub import PcDeviceBridge


async def async_setup_entry(
    hass: HomeAssistant, entry: ConfigEntry, async_add_entities: AddEntitiesCallback
) -> None:
    bridge: PcDeviceBridge = entry.runtime_data
    bridge.register_platform("notify", async_add_entities, PcBridgeNotifyEntity)


class PcBridgeNotifyEntity(PcBridgeEntity, NotifyEntity):
    """Notification entity forwarding messages to the paired PC."""

    async def async_send_message(self, message: str, title: str | None = None) -> None:
        await self.bridge.send_command(
            self.entity_key,
            "send",
            {"title": title or "", "message": message},
        )
