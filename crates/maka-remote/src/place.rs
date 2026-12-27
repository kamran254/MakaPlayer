//! جای کامپیوتر در شبکه‌ها: نشانی‌هایش و شناسه‌ای که ویندوز به هر شبکه داده است.

use std::net::{IpAddr, Ipv4Addr};

/// یک نشانی این کامپیوتر در شبکهٔ داخلی.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub ip: Ipv4Addr,
    /// شناسهٔ ثابت همان شبکه؛ بیرون از ویندوز یا برای کارت بی‌شبکه معلوم نیست.
    pub network: Option<String>,
    /// کارت مجازی یا VPN؛ گوشی به آن نمی‌رسد.
    pub made_up: bool,
}

/// نشانی‌های خانگی؛ محتمل‌ترین اول است. ممکن است چند ده میلی‌ثانیه طول بکشد.
pub fn look_around() -> Vec<Host> {
    let networks = networks();
    let found = if_addrs::get_if_addrs().unwrap_or_default();
    rank(found.iter().filter_map(|card| {
        let IpAddr::V4(ip) = card.ip() else {
            return None;
        };
        #[cfg(windows)]
        let adapter = same_form(&card.adapter_name);
        #[cfg(not(windows))]
        let adapter = same_form(&card.name);
        let network = networks.iter().find(|(a, _)| *a == adapter);
        Some((card.name.as_str(), ip, network.map(|(_, n)| n.clone())))
    }))
}

fn rank<'a>(found: impl Iterator<Item = (&'a str, Ipv4Addr, Option<String>)>) -> Vec<Host> {
    let mut hosts: Vec<_> = found
        .filter(|(_, ip, _)| ip.is_private())
        .map(|(name, ip, network)| {
            let name = name.to_ascii_lowercase();
            let made_up = [
                "virtual",
                "vethernet",
                "vmware",
                "vpn",
                "tun",
                "tap",
                "docker",
                "wsl",
                "br-",
            ];
            Host {
                ip,
                network,
                made_up: made_up.iter().any(|word| name.contains(word)),
            }
        })
        .collect();
    hosts.sort_by_key(|host| {
        let home = match host.ip.octets() {
            [192, 168, ..] => 0,
            [10, ..] => 1,
            _ => 2,
        };
        (host.made_up, home, host.ip)
    });
    hosts.dedup_by_key(|host| host.ip);
    hosts
}

/// شناسهٔ کارت شبکه در دو جای ویندوز با و بدون آکولاد نوشته می‌شود.
fn same_form(id: &str) -> String {
    id.trim_matches(['{', '}']).to_ascii_uppercase()
}

/// شناسهٔ کارت شبکه و شبکه‌ای که به آن وصل است.
#[cfg(windows)]
fn networks() -> Vec<(String, String)> {
    use windows::Win32::Networking::NetworkListManager::{INetworkListManager, NetworkListManager};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    };

    // نخ تازه، چون نوع راه‌اندازی COM در نخ صداکننده معلوم نیست.
    let ask = || unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return Vec::new();
        }
        let read = || -> windows::core::Result<Vec<(String, String)>> {
            let manager: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
            let list = manager.GetNetworkConnections()?;
            let mut all = Vec::new();
            loop {
                let mut next = [None];
                list.Next(&mut next, None)?;
                let [Some(connection)] = next else {
                    return Ok(all);
                };
                let network = connection.GetNetwork()?.GetNetworkId()?;
                let adapter = connection.GetAdapterId()?;
                all.push((
                    same_form(&format!("{adapter:?}")),
                    same_form(&format!("{network:?}")),
                ));
            }
        };
        let networks = read().unwrap_or_else(|e| {
            eprintln!("networks: {e}");
            Vec::new()
        });
        CoUninitialize();
        networks
    };
    std::thread::spawn(ask).join().unwrap_or_default()
}

#[cfg(not(windows))]
fn networks() -> Vec<(String, String)> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_addresses_come_before_virtual_ones() {
        let found = [
            ("vEthernet (Default Switch)", [172, 20, 64, 1]),
            ("Wi-Fi", [192, 168, 1, 7]),
            ("Local Area Connection", [100, 64, 0, 6]),
            ("ExpressVPN", [10, 8, 0, 2]),
            ("Ethernet", [10, 0, 0, 5]),
            ("Loopback", [127, 0, 0, 1]),
        ];
        let hosts = rank(found.map(|(n, ip)| (n, ip.into(), None)).into_iter());
        let order: Vec<_> = hosts
            .iter()
            .map(|h| (h.ip.octets()[0], h.made_up))
            .collect();
        assert_eq!(order, [(192, false), (10, false), (10, true), (172, true)]);
    }

    #[test]
    fn adapter_ids_match_with_and_without_braces() {
        assert_eq!(same_form("{0a1B}"), same_form("0A1b"));
    }
}
