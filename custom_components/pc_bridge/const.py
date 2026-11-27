"""Constants for PC Bridge."""

from homeassistant.const import Platform

DOMAIN = "pc_bridge"

CONF_DEVICE_ID = "device_id"
CONF_DEVICE_NAME = "device_name"
CONF_DEVICE_TOKEN = "device_token"
CONF_HOST = "host"
CONF_PORT = "port"
CONF_PIN = "pin"

WS_PATH = "/api/pc_bridge/ws"

PLATFORMS: list[Platform] = [
    Platform.BINARY_SENSOR,
    Platform.SENSOR,
    Platform.NOTIFY,
    Platform.MEDIA_PLAYER,
    Platform.BUTTON,
    Platform.SWITCH,
    Platform.NUMBER,
]
