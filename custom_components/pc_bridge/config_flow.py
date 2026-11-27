"""Config flow for PC Bridge."""

from __future__ import annotations

import secrets
from typing import Any

import voluptuous as vol

from homeassistant.config_entries import ConfigFlow, ConfigFlowResult
from homeassistant.helpers import instance_id
from homeassistant.helpers.aiohttp_client import async_get_clientsession
from homeassistant.helpers.network import NoURLAvailableError, get_url
from homeassistant.helpers.service_info.zeroconf import ZeroconfServiceInfo

from .const import (
    CONF_DEVICE_ID,
    CONF_DEVICE_NAME,
    CONF_DEVICE_TOKEN,
    CONF_HOST,
    CONF_PIN,
    CONF_PORT,
    DOMAIN,
    WS_PATH,
)
from .pairing import PairingError, perform_pin_pairing


def _build_ws_url(hass: Any) -> str:
    try:
        base = get_url(hass, allow_external=False, prefer_external=False)
    except NoURLAvailableError:
        base = "http://homeassistant.local:8123"
    if base.startswith("https://"):
        ws_base = "wss://" + base[len("https://") :]
    elif base.startswith("http://"):
        ws_base = "ws://" + base[len("http://") :]
    else:
        ws_base = f"ws://{base}"
    return ws_base.rstrip("/") + WS_PATH


class PcBridgeConfigFlow(ConfigFlow, domain=DOMAIN):
    """Handle a config flow for PC Bridge."""

    VERSION = 1

    def __init__(self) -> None:
        self._discovered: dict[str, Any] = {}

    async def async_step_zeroconf(
        self, discovery_info: ZeroconfServiceInfo
    ) -> ConfigFlowResult:
        """Handle Zeroconf discovery from _pc-bridge._tcp.local."""
        props = discovery_info.properties or {}
        device_id = str(props.get("id") or "").strip()
        if not device_id:
            return self.async_abort(reason="missing_device_id")

        host = discovery_info.host
        port = discovery_info.port or 49152
        device_name = str(props.get("name") or discovery_info.name.split(".")[0]).strip()
        is_pairing = str(props.get("pairing") or "0").strip() == "1"

        await self.async_set_unique_id(device_id)
        # Always keep the latest IP/port updated for already-paired PCs.
        self._abort_if_unique_id_configured(
            updates={
                CONF_HOST: host,
                CONF_PORT: port,
                CONF_DEVICE_NAME: device_name,
            }
        )

        if not is_pairing:
            return self.async_abort(reason="not_pairing")

        self._discovered = {
            CONF_DEVICE_ID: device_id,
            CONF_DEVICE_NAME: device_name,
            CONF_HOST: host,
            CONF_PORT: port,
        }
        self.context["title_placeholders"] = {"name": device_name}
        return await self.async_step_zeroconf_confirm()

    async def async_step_zeroconf_confirm(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Ask the user for the 4-digit PIN displayed on the PC."""
        errors: dict[str, str] = {}
        if user_input is not None:
            pin = str(user_input.get(CONF_PIN, "")).strip()
            if len(pin) != 4 or not pin.isdigit():
                errors[CONF_PIN] = "invalid_pin_format"
            else:
                device_token = secrets.token_urlsafe(32)
                ha_uuid = await instance_id.async_get(self.hass)
                ha_name = self.hass.config.location_name or "Home Assistant"
                ws_url = _build_ws_url(self.hass)
                session = async_get_clientsession(self.hass)
                try:
                    await perform_pin_pairing(
                        session=session,
                        host=self._discovered[CONF_HOST],
                        port=int(self._discovered[CONF_PORT]),
                        pin=pin,
                        ha_uuid=ha_uuid,
                        ha_name=ha_name,
                        ws_url=ws_url,
                        device_token=device_token,
                    )
                    return self.async_create_entry(
                        title=self._discovered[CONF_DEVICE_NAME],
                        data={
                            CONF_DEVICE_ID: self._discovered[CONF_DEVICE_ID],
                            CONF_DEVICE_NAME: self._discovered[CONF_DEVICE_NAME],
                            CONF_HOST: self._discovered[CONF_HOST],
                            CONF_PORT: int(self._discovered[CONF_PORT]),
                            CONF_DEVICE_TOKEN: device_token,
                        },
                    )
                except PairingError as err:
                    errors["base"] = err.reason

        return self.async_show_form(
            step_id="zeroconf_confirm",
            data_schema=vol.Schema({vol.Required(CONF_PIN): str}),
            description_placeholders={
                "name": self._discovered.get(CONF_DEVICE_NAME, "PC"),
                "host": self._discovered.get(CONF_HOST, ""),
            },
            errors=errors,
        )

    async def async_step_user(
        self, user_input: dict[str, Any] | None = None
    ) -> ConfigFlowResult:
        """Manual pairing fallback when mDNS is unavailable across subnets."""
        errors: dict[str, str] = {}
        if user_input is not None:
            host = str(user_input[CONF_HOST]).strip()
            port = int(user_input[CONF_PORT])
            pin = str(user_input[CONF_PIN]).strip()
            device_name = str(user_input.get(CONF_DEVICE_NAME) or host).strip()
            device_id = str(user_input.get(CONF_DEVICE_ID) or f"{host}:{port}").strip()
            if len(pin) != 4 or not pin.isdigit():
                errors[CONF_PIN] = "invalid_pin_format"
            else:
                await self.async_set_unique_id(device_id)
                self._abort_if_unique_id_configured()
                device_token = secrets.token_urlsafe(32)
                ha_uuid = await instance_id.async_get(self.hass)
                ha_name = self.hass.config.location_name or "Home Assistant"
                ws_url = _build_ws_url(self.hass)
                session = async_get_clientsession(self.hass)
                try:
                    await perform_pin_pairing(
                        session=session,
                        host=host,
                        port=port,
                        pin=pin,
                        ha_uuid=ha_uuid,
                        ha_name=ha_name,
                        ws_url=ws_url,
                        device_token=device_token,
                    )
                    return self.async_create_entry(
                        title=device_name,
                        data={
                            CONF_DEVICE_ID: device_id,
                            CONF_DEVICE_NAME: device_name,
                            CONF_HOST: host,
                            CONF_PORT: port,
                            CONF_DEVICE_TOKEN: device_token,
                        },
                    )
                except PairingError as err:
                    errors["base"] = err.reason

        return self.async_show_form(
            step_id="user",
            data_schema=vol.Schema(
                {
                    vol.Required(CONF_HOST): str,
                    vol.Required(CONF_PORT, default=49152): vol.All(
                        vol.Coerce(int), vol.Range(min=1, max=65535)
                    ),
                    vol.Required(CONF_PIN): str,
                    vol.Optional(CONF_DEVICE_NAME): str,
                }
            ),
            errors=errors,
        )
