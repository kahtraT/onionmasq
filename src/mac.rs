// Copyright (c) 2021, The Tor Project, Inc.
// See LICENSE for licensing information.

use std::convert::TryInto;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MacAddressParseError {
    InvalidLength,
    InvalidCharacter,
}

impl std::fmt::Display for MacAddressParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match *self {
            MacAddressParseError::InvalidLength => write!(f, "Invalid Length of MAC Address"),
            MacAddressParseError::InvalidCharacter => write!(f, "Invalid Character in MAC Address"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MacAddress {
    address: [u8; 6],
}

impl MacAddress {
    pub fn new(address: [u8; 6]) -> MacAddress {
        MacAddress { address }
    }

    pub fn address(&self) -> [u8; 6] {
        self.address
    }
}

impl std::fmt::Display for MacAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "{:<02x}:{:<02x}:{:<02x}:{:<02x}:{:<02x}:{:<02x}",
            self.address[0],
            self.address[1],
            self.address[2],
            self.address[3],
            self.address[4],
            self.address[5]
        )
    }
}

impl From<[u8; 6]> for MacAddress {
    fn from(address: [u8; 6]) -> Self {
        MacAddress::new(address)
    }
}

impl std::str::FromStr for MacAddress {
    type Err = MacAddressParseError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let address = input
            .split(|x| x == ':')
            .map(|x| u8::from_str_radix(x, 16).map_err(|_| MacAddressParseError::InvalidCharacter))
            .collect::<Result<Vec<u8>, MacAddressParseError>>()?;

        Ok(MacAddress::new(
            address
                .try_into()
                .map_err(|_| MacAddressParseError::InvalidLength)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_address_parsing() {
        let mac = "01:23:45:67:89:f0".parse::<MacAddress>().unwrap();
        assert_eq!(mac.address(), [0x01, 0x23, 0x45, 0x67, 0x89, 0xf0]);
    }

    #[test]
    fn mac_address_parsing_errors() {
        let err = "01:23:45:67:89:FF:FF".parse::<MacAddress>().unwrap_err();
        assert_eq!(err, MacAddressParseError::InvalidLength);

        let err = "01:23:45".parse::<MacAddress>().unwrap_err();
        assert_eq!(err, MacAddressParseError::InvalidLength);

        let err = "01:23:45:67:89:tt".parse::<MacAddress>().unwrap_err();
        assert_eq!(err, MacAddressParseError::InvalidCharacter);

        // FIXME(ahf): This is not correct behaviour, but we keep the test around to detect it
        // later. This case should return InvalidLength.
        let err = "".parse::<MacAddress>().unwrap_err();
        assert_eq!(err, MacAddressParseError::InvalidCharacter);
    }

    #[test]
    fn mac_address_format() {
        let mac = "01:23:45:67:89:Ff".parse::<MacAddress>().unwrap();
        assert_eq!(format!("{}", mac), "01:23:45:67:89:ff");
    }
}
