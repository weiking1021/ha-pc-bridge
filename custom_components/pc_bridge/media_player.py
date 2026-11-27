"""Declarative media_player platform for PC Bridge."""

from __future__ import annotations

from typing import Any

from homeassistant.components import media_source
from homeassistant.components.media_player import (
    BrowseMedia,
    MediaPlayerEntity,
    MediaPlayerEntityFeature,
    MediaPlayerState,
    async_process_play_media_url,
)
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .entity import PcBridgeEntity
from .hub import PcDeviceBridge

_FEATURE_MAP = {
    "play": MediaPlayerEntityFeature.PLAY,
    "pause": MediaPlayerEntityFeature.PAUSE,
    "stop": MediaPlayerEntityFeature.STOP,
    "next": MediaPlayerEntityFeature.NEXT_TRACK,
    "previous": MediaPlayerEntityFeature.PREVIOUS_TRACK,
    "volume_set": MediaPlayerEntityFeature.VOLUME_SET,
    "volume_mute": MediaPlayerEntityFeature.VOLUME_MUTE,
    "volume_step": MediaPlayerEntityFeature.VOLUME_STEP,
    "play_media": MediaPlayerEntityFeature.PLAY_MEDIA,
    "browse_media": MediaPlayerEntityFeature.BROWSE_MEDIA,
}

_STATE_MAP = {
    "playing": MediaPlayerState.PLAYING,
    "paused": MediaPlayerState.PAUSED,
    "idle": MediaPlayerState.IDLE,
    "off": MediaPlayerState.OFF,
    "standby": MediaPlayerState.OFF,
}


async def async_setup_entry(
    hass: HomeAssistant, entry: ConfigEntry, async_add_entities: AddEntitiesCallback
) -> None:
    bridge: PcDeviceBridge = entry.runtime_data
    bridge.register_platform("media_player", async_add_entities, PcBridgeMediaPlayer)


class PcBridgeMediaPlayer(PcBridgeEntity, MediaPlayerEntity):
    """Generic media_player reflecting and controlling the PC's media session & volume."""

    def __init__(self, bridge: PcDeviceBridge, spec: dict[str, Any]) -> None:
        super().__init__(bridge, spec)
        self._media_meta_cache: dict[str, dict[str, str]] = {}
        feats = MediaPlayerEntityFeature(0)
        for name in spec.get("features") or [
            "play",
            "pause",
            "next",
            "previous",
            "volume_set",
            "volume_mute",
            "play_media",
            "browse_media",
        ]:
            if name in _FEATURE_MAP:
                feats |= _FEATURE_MAP[name]
        self._attr_supported_features = feats

    def _attrs(self) -> dict[str, Any]:
        entry = self.bridge.states.get(self.entity_key)
        return entry[1] if entry else {}

    @property
    def state(self) -> MediaPlayerState:
        entry = self.bridge.states.get(self.entity_key)
        if entry is None:
            return MediaPlayerState.IDLE
        return _STATE_MAP.get(str(entry[0]).lower(), MediaPlayerState.IDLE)

    @property
    def media_title(self) -> str | None:
        return self._attrs().get("media_title")

    @property
    def media_artist(self) -> str | None:
        return self._attrs().get("media_artist")

    @property
    def media_album_name(self) -> str | None:
        return self._attrs().get("media_album_name")

    @property
    def media_image_url(self) -> str | None:
        return self._attrs().get("entity_picture") or self._attrs().get("media_image_url")

    @property
    def volume_level(self) -> float | None:
        val = self._attrs().get("volume_level")
        return float(val) if val is not None else None

    @property
    def is_volume_muted(self) -> bool | None:
        val = self._attrs().get("is_volume_muted")
        return bool(val) if val is not None else None

    async def async_media_play(self) -> None:
        await self.bridge.send_command(self.entity_key, "play")

    async def async_media_pause(self) -> None:
        await self.bridge.send_command(self.entity_key, "pause")

    async def async_media_stop(self) -> None:
        await self.bridge.send_command(self.entity_key, "stop")

    async def async_media_next_track(self) -> None:
        await self.bridge.send_command(self.entity_key, "next")

    async def async_media_previous_track(self) -> None:
        await self.bridge.send_command(self.entity_key, "previous")

    async def async_set_volume_level(self, volume: float) -> None:
        await self.bridge.send_command(self.entity_key, "volume_set", {"volume_level": volume})

    async def async_mute_volume(self, mute: bool) -> None:
        await self.bridge.send_command(self.entity_key, "volume_mute", {"mute": mute})

    def _cache_browse_media(self, item: BrowseMedia, depth: int = 0) -> None:
        if item.media_content_id and item.title:
            entry: dict[str, str] = {"title": item.title}
            if item.thumbnail:
                entry["thumbnail"] = item.thumbnail
            self._media_meta_cache[item.media_content_id] = entry
        if depth < 2 and item.children:
            for child in item.children:
                self._cache_browse_media(child, depth + 1)

    async def async_play_media(
        self, media_type: str, media_id: str, **kwargs: Any
    ) -> None:
        original_media_id = media_id
        extra = dict(kwargs.get("extra") or {})
        metadata = extra.get("metadata") if isinstance(extra.get("metadata"), dict) else {}
        cached = self._media_meta_cache.get(original_media_id) or {}

        if not extra.get("title"):
            if metadata.get("title"):
                extra["title"] = metadata["title"]
            elif cached.get("title"):
                extra["title"] = cached["title"]
            elif media_source.is_media_source_id(original_media_id):
                try:
                    browse = await media_source.async_browse_media(
                        self.hass, original_media_id
                    )
                    if browse and browse.title:
                        extra["title"] = browse.title
                except Exception:
                    pass

        if not extra.get("artist") and metadata.get("artist"):
            extra["artist"] = metadata["artist"]

        thumb = extra.get("thumb") or metadata.get("thumb") or cached.get("thumbnail")
        if isinstance(thumb, str) and thumb.strip():
            if thumb.startswith("/"):
                thumb = async_process_play_media_url(self.hass, thumb)
            extra["thumb"] = thumb

        if media_source.is_media_source_id(media_id):
            play_item = await media_source.async_resolve_media(
                self.hass, media_id, self.entity_id
            )
            media_id = async_process_play_media_url(self.hass, play_item.url)
            media_type = play_item.mime_type
        elif media_id.startswith("/"):
            media_id = async_process_play_media_url(self.hass, media_id)

        await self.bridge.send_command(
            self.entity_key,
            "play_media",
            {
                "media_id": media_id,
                "media_type": media_type,
                "extra": extra,
            },
        )

    async def async_browse_media(
        self,
        media_content_type: str | None = None,
        media_content_id: str | None = None,
    ) -> BrowseMedia:
        res = await media_source.async_browse_media(
            self.hass,
            media_content_id,
            content_filter=lambda item: not item.media_content_type.startswith("image/"),
        )
        self._cache_browse_media(res)
        return res
