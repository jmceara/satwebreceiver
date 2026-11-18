// SPDX-License-Identifier: GPL-3.0-or-later

//! The roles of an RGB composition: the three colour channels of the result, each fed by one source.

use std::fmt;

/// A colour channel of the composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    /// The red channel of the result.
    Red,
    /// The green channel of the result.
    Green,
    /// The blue channel of the result.
    Blue,
}

/// The roles in the order every list of them follows: red, green, blue. A tie (the same number of
/// pixels, the same time) is always resolved in this order.
pub const ROLES: [Role; 3] = [Role::Red, Role::Green, Role::Blue];

impl Role {
    /// The identifier used in a recipe and in the API: `red`, `green` or `blue`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Green => "green",
            Self::Blue => "blue",
        }
    }

    /// The role with this identifier.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        ROLES.into_iter().find(|role| role.id() == id)
    }

    /// The position of the role in [`ROLES`] (and the offset of its sample in an RGB pixel).
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Red => 0,
            Self::Green => 1,
            Self::Blue => 2,
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roles_have_stable_identifiers_and_positions() {
        let ids: Vec<&str> = ROLES.iter().map(|r| r.id()).collect();
        assert_eq!(ids, ["red", "green", "blue"]);
        for (n, role) in ROLES.into_iter().enumerate() {
            assert_eq!(role.index(), n);
            assert_eq!(Role::from_id(role.id()), Some(role));
            assert_eq!(role.to_string(), role.id());
        }
        assert_eq!(Role::from_id("Red"), None);
        assert_eq!(Role::from_id("alpha"), None);
    }
}
