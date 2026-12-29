//! Waking another computer in the same network (Wake-on-LAN): a packet to everyone there with the number of its network card, which
//! the card itself waits for while the rest sleeps. Whether it does is up to the settings of that computer.

use std::ffi::CStr;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

/// The number of a network card
pub type Mac = [u8; 6];

/// Nobody listens there, but some cards only look at packets to it.
const PORT: u16 = 9;
const MOST: usize = 8;

/// What the network cards of this computer are called, and where they are: addresses with their masks
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Cards {
    pub macs: Vec<Mac>,
    pub nets: Vec<(Ipv4Addr, Ipv4Addr)>,
}

pub fn cards() -> Cards {
    let mut cards = Cards::default();
    interfaces(|name, what| match what {
        What::Card(mac) if is_real(name) && is_card(&mac) && cards.macs.len() < MOST => {
            cards.macs.push(mac)
        }
        What::Net(own, mask) => cards.nets.push((own, mask)),
        What::Card(_) => {}
    });
    cards.macs.sort_unstable();
    cards.macs.dedup();
    cards
}

/// Whether it is in a network of one of our cards. At some universities, those have addresses that aren't private.
pub fn is_beside_us(address: &SocketAddr) -> bool {
    /// Something larger isn't one network of a home or an office.
    const LARGEST: u32 = 16;
    cards()
        .nets
        .iter()
        .any(|net| net.1.to_bits().leading_ones() >= LARGEST && is_in(net, address))
}

/// Send the packet for a computer to each network that both are in. Returns whether there was one.
pub fn wake(macs: &[Mac], addresses: &[SocketAddr]) -> bool {
    let nets = cards().nets;
    let shared = nets
        .iter()
        .filter(|net| addresses.iter().any(|there| is_in(net, there)));
    let mut is_sent = false;
    for (own, mask) in shared {
        let Ok(socket) = UdpSocket::bind((*own, 0)) else {
            continue;
        };
        if socket.set_broadcast(true).is_err() {
            continue;
        }
        for mac in macs.iter().filter(|m| is_card(m)).take(MOST) {
            is_sent |= socket
                .send_to(&packet(mac), (everyone(*own, *mask), PORT))
                .is_ok();
        }
    }
    is_sent
}

fn packet(mac: &Mac) -> Vec<u8> {
    let mut packet = vec![0xff; 6];
    for _ in 0..16 {
        packet.extend_from_slice(mac);
    }
    packet
}

fn everyone(own: Ipv4Addr, mask: Ipv4Addr) -> Ipv4Addr {
    Ipv4Addr::from(own.to_bits() | !mask.to_bits())
}

fn is_in((own, mask): &(Ipv4Addr, Ipv4Addr), there: &SocketAddr) -> bool {
    let SocketAddr::V4(there) = there else {
        return false;
    };
    let mask = mask.to_bits();
    // With a mask of 31 or 32 bits, there is nobody to tell.
    let is_net = (8..=30).contains(&mask.leading_ones());
    is_net && own.to_bits() & mask == there.ip().to_bits() & mask
}

/// One that belongs to a single card
fn is_card(mac: &Mac) -> bool {
    *mac != [0; 6] && mac[0] & 1 == 0
}

/// Whether there is a card, and not only a bridge or something of a virtual machine
fn is_real(name: &str) -> bool {
    match cfg!(target_os = "macos") {
        true => name.starts_with("en"),
        false => {
            !name.contains(['/', '.'])
                && std::path::Path::new("/sys/class/net")
                    .join(name)
                    .join("device")
                    .exists()
        }
    }
}

enum What {
    Card(Mac),
    Net(Ipv4Addr, Ipv4Addr),
}

fn interfaces(mut each: impl FnMut(&str, What)) {
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: it only writes where the list begins, which is freed below.
    if unsafe { libc::getifaddrs(&raw mut first) } != 0 {
        return;
    }
    let mut next = first;
    while !next.is_null() {
        // SAFETY: the list is valid until `freeifaddrs`, and so are its pointers.
        let one = unsafe { &*next };
        next = one.ifa_next;
        let is = |flag: libc::c_int| one.ifa_flags & flag as libc::c_uint != 0;
        let is_fine = is(libc::IFF_UP) && is(libc::IFF_BROADCAST) && !is(libc::IFF_LOOPBACK);
        if !is_fine || one.ifa_addr.is_null() || one.ifa_name.is_null() {
            continue;
        }
        // SAFETY: a name that ends with a zero, as the system has made it
        let name = unsafe { CStr::from_ptr(one.ifa_name) }.to_string_lossy();
        // SAFETY: an address begins with its family, which says how large it is.
        let what = unsafe {
            match i32::from((*one.ifa_addr).sa_family) {
                libc::AF_INET if !one.ifa_netmask.is_null() => {
                    Some(What::Net(v4(one.ifa_addr), v4(one.ifa_netmask)))
                }
                _ => card(one.ifa_addr).map(What::Card),
            }
        };
        if let Some(what) = what {
            each(&name, what);
        }
    }
    // SAFETY: this is the list from above, and nothing points into it any more.
    unsafe { libc::freeifaddrs(first) };
}

/// # Safety
/// It has to point to an address of the family `AF_INET`.
unsafe fn v4(address: *const libc::sockaddr) -> Ipv4Addr {
    // SAFETY: see above
    let address = unsafe { address.cast::<libc::sockaddr_in>().read_unaligned() };
    Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr))
}

/// # Safety
/// It has to point to an address that the system has made.
#[cfg(target_os = "linux")]
unsafe fn card(address: *const libc::sockaddr) -> Option<Mac> {
    // SAFETY: see above. The rest is only read if it is of this kind.
    let card = unsafe {
        if i32::from((*address).sa_family) != libc::AF_PACKET {
            return None;
        }
        address.cast::<libc::sockaddr_ll>().read_unaligned()
    };
    let is_ethernet = card.sll_hatype == libc::ARPHRD_ETHER && card.sll_halen == 6;
    is_ethernet
        .then(|| card.sll_addr.first_chunk().copied())
        .flatten()
}

/// # Safety
/// It has to point to an address that the system has made.
#[cfg(target_os = "macos")]
unsafe fn card(address: *const libc::sockaddr) -> Option<Mac> {
    const ETHERNET: u8 = 6;
    // SAFETY: see above. Its name and the number come one after the other in `sdl_data`, and it says how long all of it is.
    unsafe {
        if i32::from((*address).sa_family) != libc::AF_LINK {
            return None;
        }
        let link = address.cast::<libc::sockaddr_dl>();
        let (length, name) = (usize::from((*link).sdl_len), usize::from((*link).sdl_nlen));
        let from = std::mem::offset_of!(libc::sockaddr_dl, sdl_data) + name;
        if (*link).sdl_type != ETHERNET || (*link).sdl_alen != 6 || from + 6 > length {
            return None;
        }
        Some(
            address
                .cast::<u8>()
                .add(from)
                .cast::<Mac>()
                .read_unaligned(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sent() {
        let packet = packet(&[1, 2, 3, 4, 5, 6]);
        assert_eq!(packet.len(), 102);
        assert_eq!(
            (&packet[..6], &packet[96..]),
            (&[0xff; 6][..], &[1, 2, 3, 4, 5, 6][..])
        );
    }

    #[test]
    fn who_is_in_the_same_network() {
        let net = |own: [u8; 4], mask: [u8; 4]| (Ipv4Addr::from(own), Ipv4Addr::from(mask));
        let home = net([192, 168, 1, 7], [255, 255, 255, 0]);
        assert!(is_in(&home, &"192.168.1.20:4000".parse().unwrap()));
        assert!(!is_in(&home, &"192.168.2.20:4000".parse().unwrap()));
        assert!(!is_in(&home, &"[fe80::1]:4000".parse().unwrap()));
        assert!(!is_in(
            &net([10, 0, 0, 1], [255; 4]),
            &"10.0.0.1:1".parse().unwrap()
        ));
        assert!(!is_in(
            &net([10, 0, 0, 1], [0; 4]),
            &"10.0.0.1:1".parse().unwrap()
        ));
        assert_eq!(everyone(home.0, home.1), Ipv4Addr::new(192, 168, 1, 255));
    }

    #[test]
    fn numbers_of_cards() {
        assert!(is_card(&[2, 0, 0, 0, 0, 1]));
        assert!(!is_card(&[0; 6]) && !is_card(&[0xff; 6]));
        // Whatever this computer has, nobody can be woken without a network in common.
        assert!(cards().macs.iter().all(is_card));
        assert!(!wake(
            &[[2, 0, 0, 0, 0, 1]],
            &["127.0.0.1:1".parse().unwrap()]
        ));
    }
}
