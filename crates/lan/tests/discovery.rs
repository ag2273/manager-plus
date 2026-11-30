use std::time::Duration;

use manager_lan::discovery::{advertise, discover};

#[test]
fn a_server_announced_on_the_network_is_found_with_its_business_name() {
    let _on = advertise("شركة النور", "shop-pc", 47_123).expect("advertises");
    let found = discover(Duration::from_millis(1500));
    assert!(
        found
            .iter()
            .any(|f| f.name == "شركة النور" && f.port == 47_123),
        "{found:?}"
    );
}

mod choosing_the_address {
    use std::net::Ipv4Addr;

    use manager_lan::discovery::best_address;

    fn ip(text: &str) -> Ipv4Addr {
        text.parse().unwrap()
    }

    /** The cashier PC's own interfaces: its shop network, and a Docker bridge. */
    fn cashier() -> Vec<(Ipv4Addr, Ipv4Addr)> {
        vec![
            (ip("192.168.1.20"), ip("255.255.255.0")),
            (ip("172.17.0.1"), ip("255.255.0.0")),
        ]
    }

    #[test]
    fn the_servers_address_on_the_cashiers_own_network_wins_over_a_virtual_or_vpn_one() {
        // A server PC with a VPN (10.8.x), Hyper-V (172.25.x) and the shop network.
        let server = [ip("10.8.0.6"), ip("172.25.160.1"), ip("192.168.1.5")];
        assert_eq!(best_address(&server, &cashier()), Some(ip("192.168.1.5")));
    }

    #[test]
    fn an_address_the_cashier_pc_has_itself_is_its_own_virtual_adapter_not_the_server() {
        // Both PCs have Docker's bridge at 172.17.0.1; only the shop address reaches the server.
        let server = [ip("172.17.0.1"), ip("192.168.1.5")];
        assert_eq!(best_address(&server, &cashier()), Some(ip("192.168.1.5")));
    }

    #[test]
    fn with_no_shared_network_a_private_address_comes_before_others() {
        let server = [ip("100.64.3.2"), ip("169.254.10.1"), ip("10.0.0.7")];
        assert_eq!(best_address(&server, &[]), Some(ip("10.0.0.7")));
        assert_eq!(best_address(&[], &cashier()), None);
    }

    #[test]
    fn the_server_on_this_same_pc_is_found_at_its_own_address() {
        let server = [ip("192.168.1.20")];
        assert_eq!(best_address(&server, &cashier()), Some(ip("192.168.1.20")));
    }
}
