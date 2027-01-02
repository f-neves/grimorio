//! O convite que o computador mostra num QR: onde ele está, a impressão digital do certificado e o
//! código deste envio, que vale uma vez. Fica só na memória.

use std::fmt;
use std::net::Ipv4Addr;

use crate::heard::WrongCode;

/// Como o texto do QR começa. O número é o da conversa: outra forma dela muda o número.
const KIND: &str = "GRIMORIO:1:";
/// O SHA-256 do certificado e os 16 bytes do código, em base64 sem os sinais de igual.
const SEAL: usize = 43;
const CODE: usize = 22;

#[derive(Clone, PartialEq, Eq)]
pub struct Invite {
    pub address: Ipv4Addr,
    pub port: u16,
    pub seal: String,
    pub code: String,
}

/// O código e o endereço não podem parar num registro.
impl fmt::Debug for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invite")
    }
}

impl Invite {
    /// Do texto do QR. Só aceita as três faixas que nunca saem para a internet, e só em números: um
    /// nome faria perguntar por ele lá fora.
    pub fn read(text: &str) -> Result<Self, WrongCode> {
        let rest = text.strip_prefix(KIND).ok_or(WrongCode::NotOurs)?;
        let parts: Vec<&str> = rest.split(':').collect();
        let [address, port, seal, code] = parts[..] else {
            return Err(WrongCode::NotOurs);
        };
        let address: Ipv4Addr = address.parse().map_err(|_| WrongCode::NotOurs)?;
        let is_port = port.bytes().all(|own| own.is_ascii_digit());
        let port: u16 = port.parse().map_err(|_| WrongCode::NotOurs)?;
        if !is_port || port == 0 || !is_base64(seal, SEAL) || !is_base64(code, CODE) {
            return Err(WrongCode::NotOurs);
        }
        if !address.is_private() {
            return Err(WrongCode::NotHome);
        }
        Ok(Self {
            address,
            port,
            seal: seal.to_owned(),
            code: code.to_owned(),
        })
    }
}

fn is_base64(text: &str, long: usize) -> bool {
    let is_sign = |own: u8| own.is_ascii_alphanumeric() || own == b'-' || own == b'_';
    text.len() == long && text.bytes().all(is_sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(address: &str, port: &str) -> String {
        format!(
            "{KIND}{address}:{port}:{}:{}",
            "s".repeat(43),
            "c".repeat(22)
        )
    }

    #[test]
    fn only_a_home_address_is_accepted() {
        for home in ["10.0.0.1", "172.16.0.9", "172.31.255.1", "192.168.0.105"] {
            let invite = Invite::read(&text(home, "53124"));
            let got = invite.map(|own| (own.address.to_string(), own.port));
            assert_eq!(got, Ok((home.to_owned(), 53124)));
        }
        for far in [
            "8.8.8.8",
            "172.15.0.1",
            "172.32.0.1",
            "192.169.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
        ] {
            assert_eq!(
                Invite::read(&text(far, "80")),
                Err(WrongCode::NotHome),
                "{far}"
            );
        }
    }

    #[test]
    fn another_text_is_not_ours() {
        let good = text("10.0.0.1", "80");
        let all = [
            String::new(),
            "https://exemplo.com".to_owned(),
            good.replace("GRIMORIO:1", "GRIMORIO:2"),
            good.replace("GRIMORIO", "PROVA-CAPTURA"),
            format!("{good}:mais"),
            format!("{good}c"),
            good.replace('s', "+"),
            text("casa.exemplo.com", "80"),
            text("010.0.0.1", "80"),
            text("10.0.0", "80"),
            text("[fd00::1]", "80"),
            text("10.0.0.1", "0"),
            text("10.0.0.1", "65536"),
            text("10.0.0.1", "+80"),
            text("10.0.0.1", ""),
        ];
        for own in all {
            assert_eq!(Invite::read(&own), Err(WrongCode::NotOurs), "{own}");
        }
    }

    #[test]
    fn nothing_of_it_is_written_by_accident() {
        let invite = Invite::read(&text("10.0.0.1", "80"));
        assert_eq!(format!("{invite:?}"), "Ok(Invite)");
    }
}
