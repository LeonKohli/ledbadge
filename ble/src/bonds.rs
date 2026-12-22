//! The phones that are paired with the badge.

use crate::crypto::{Address, Key};
use crate::radio::Radio;

/// The oldest one is replaced.
const MAX_BONDS: usize = 4;
const BOND_LEN: usize = 16 + 16 + 7 + 4;
/// The size of `Bonds::to_bytes`.
pub const BONDS_LEN: usize = 16 + MAX_BONDS * BOND_LEN;

/// A phone that is paired.
#[derive(Clone, Copy)]
pub struct Bond {
    pub long_term_key: Key,
    /// Most phones change their address all the time. This key, the Identity
    /// Resolving Key (IRK), tells that an address is theirs.
    pub identity_key: Key,
    pub address: Address,
    /// `gatt::TABLE_HASH` when the phone last read the table.
    pub known_table: u32,
}

/// The keys that the badge has to keep when it is switched off.
#[derive(Clone, Copy)]
pub struct Bonds {
    /// The badge's own IRK.
    pub identity_key: Key,
    /// The newest one is first.
    bonds: [Option<Bond>; MAX_BONDS],
}

impl Bonds {
    pub const EMPTY: Self = Self { identity_key: [0; 16], bonds: [None; MAX_BONDS] };

    pub fn is_empty(&self) -> bool {
        self.bonds[0].is_none()
    }

    // Not inlined, or it would end up in RAM with the interrupt handler.
    #[inline(never)]
    pub fn find(&self, radio: &impl Radio, address: Address) -> Option<Bond> {
        let is_from = |bond: &&Bond| {
            // Zeros mean that the phone has no such key, and everyone knows them.
            let has_key = bond.identity_key != [0; 16];
            bond.address == address || has_key && address.is_private_address_of(radio, &bond.identity_key)
        };
        self.bonds.iter().flatten().find(is_from).copied()
    }

    /// Puts a bond first, and removes an older one with the same phone.
    pub fn insert(&mut self, new: Bond) {
        let is_same = |bond: &Option<Bond>| bond.is_none_or(|bond| bond.address == new.address);
        let place = self.bonds.iter().position(is_same).unwrap_or(MAX_BONDS - 1);
        self.bonds.copy_within(..place, 1);
        self.bonds[0] = Some(new);
    }

    pub fn to_bytes(self) -> [u8; BONDS_LEN] {
        let mut bytes = [0; BONDS_LEN];
        let (identity_key, rest) = bytes.split_at_mut(16);
        identity_key.copy_from_slice(&self.identity_key);
        for (to, bond) in rest.as_chunks_mut::<BOND_LEN>().0.iter_mut().zip(self.bonds.iter().flatten()) {
            to[..16].copy_from_slice(&bond.long_term_key);
            to[16..32].copy_from_slice(&bond.identity_key);
            to[32] = u8::from(bond.address.is_random);
            to[33..39].copy_from_slice(&bond.address.bytes);
            to[39..].copy_from_slice(&bond.known_table.to_le_bytes());
        }
        bytes
    }

    pub fn from_bytes(bytes: &[u8; BONDS_LEN]) -> Self {
        let at = |from: usize| core::array::from_fn(|i| bytes[from + i]);
        let bond = |i: usize| {
            let start = 16 + i * BOND_LEN;
            let bond = Bond {
                long_term_key: at(start),
                identity_key: at(start + 16),
                address: Address {
                    is_random: bytes[start + 32] != 0,
                    bytes: core::array::from_fn(|i| bytes[start + 33 + i]),
                },
                known_table: u32::from_le_bytes(core::array::from_fn(|i| bytes[start + 39 + i])),
            };
            // An unused place is empty.
            (bond.long_term_key != [0; 16]).then_some(bond)
        };
        Self { identity_key: at(0), bonds: core::array::from_fn(bond) }
    }
}
