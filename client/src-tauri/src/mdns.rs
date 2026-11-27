use mdns_sd::{IfKind, ScopedIp, ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use tokio::sync::RwLock;

const PC_BRIDGE_SERVICE_TYPE: &str = "_pc-bridge._tcp.local.";
const HA_SERVICE_TYPE: &str = "_home-assistant._tcp.local.";

#[derive(Debug, Clone)]
pub struct DiscoveredHa {
    pub fullname: String,
    pub instance_name: String,
    pub uuid: Option<String>,
    pub base_url: Option<String>,
    pub ip: Option<IpAddr>,
    pub port: u16,
}

pub struct MdnsDiscovery {
    daemon: ServiceDaemon,
    device_id: String,
    port: u16,
    discovered_ha: Arc<RwLock<HashMap<String, DiscoveredHa>>>,
    current_fullname: RwLock<Option<String>>,
}

impl MdnsDiscovery {
    pub fn start(device_id: String, device_name: String, port: u16) -> anyhow::Result<Arc<Self>> {
        let daemon = ServiceDaemon::new()?;
        let _ = daemon.disable_interface(IfKind::IPv6);

        let discovered_ha: Arc<RwLock<HashMap<String, DiscoveredHa>>> =
            Arc::new(RwLock::new(HashMap::new()));

        // Browse for Home Assistant instances
        let rx = daemon.browse(HA_SERVICE_TYPE)?;
        let ha_map = Arc::clone(&discovered_ha);
        tokio::spawn(async move {
            while let Ok(event) = rx.recv_async().await {
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let ip = info
                            .addresses
                            .iter()
                            .find_map(|a| match a {
                                ScopedIp::V4(v4) => Some(IpAddr::V4(*v4.addr())),
                                _ => None,
                            })
                            .or_else(|| {
                                info.addresses.iter().find_map(|a| match a {
                                    ScopedIp::V6(v6) if !v6.addr().is_unicast_link_local() => {
                                        Some(IpAddr::V6(*v6.addr()))
                                    }
                                    _ => None,
                                })
                            });
                        let uuid = info
                            .txt_properties
                            .get_property_val_str("uuid")
                            .map(|s| s.to_string());
                        let base_url = info
                            .txt_properties
                            .get_property_val_str("base_url")
                            .or_else(|| info.txt_properties.get_property_val_str("internal_url"))
                            .map(|s| s.to_string());

                        let instance_name = info
                            .fullname
                            .strip_suffix(HA_SERVICE_TYPE)
                            .and_then(|s| s.strip_suffix('.'))
                            .unwrap_or(&info.fullname)
                            .to_string();

                        let entry = DiscoveredHa {
                            fullname: info.fullname.clone(),
                            instance_name,
                            uuid,
                            base_url,
                            ip,
                            port: info.port,
                        };
                        ha_map.write().await.insert(info.fullname.clone(), entry);
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        ha_map.write().await.remove(&fullname);
                    }
                    _ => {}
                }
            }
        });

        let this = Arc::new(Self {
            daemon,
            device_id,
            port,
            discovered_ha,
            current_fullname: RwLock::new(None),
        });

        this.advertise_sync(&device_name, false)?;
        Ok(this)
    }

    pub fn advertise_sync(&self, device_name: &str, pairing: bool) -> anyhow::Result<()> {
        let os_str = match std::env::consts::OS {
            "windows" => "windows",
            "linux" => "linux",
            "macos" => "macos",
            other => other,
        };
        let pairing_val = if pairing { "1" } else { "0" };
        let ver = env!("CARGO_PKG_VERSION");

        let props = [
            ("id", self.device_id.as_str()),
            ("name", device_name),
            ("os", os_str),
            ("ver", ver),
            ("pairing", pairing_val),
        ];

        let safe_host = format!("pc-bridge-{}.local.", &self.device_id[..8.min(self.device_id.len())]);
        let instance = format!("pc-bridge-{}", &self.device_id[..8.min(self.device_id.len())]);

        let service_info = ServiceInfo::new(
            PC_BRIDGE_SERVICE_TYPE,
            &instance,
            &safe_host,
            "",
            self.port,
            &props[..],
        )?
        .enable_addr_auto();

        let fullname = service_info.get_fullname().to_string();
        self.daemon.register(service_info)?;
        if let Ok(mut guard) = self.current_fullname.try_write() {
            *guard = Some(fullname);
        }
        Ok(())
    }

    pub async fn update_advertisement(&self, device_name: &str, pairing: bool) -> anyhow::Result<()> {
        self.advertise_sync(device_name, pairing)
    }

    pub async fn find_ha(&self, ha_uuid: &str, ha_name: &str) -> Option<DiscoveredHa> {
        let map = self.discovered_ha.read().await;
        // Match by UUID first if HA broadcasts it in TXT
        if let Some(found) = map
            .values()
            .find(|h| h.uuid.as_deref() == Some(ha_uuid))
        {
            return Some(found.clone());
        }
        // Fallback: match by instance name
        map.values()
            .find(|h| h.instance_name.eq_ignore_ascii_case(ha_name))
            .cloned()
    }
}
