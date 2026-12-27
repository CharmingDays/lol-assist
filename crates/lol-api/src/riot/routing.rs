use crate::error::{ApiError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Platform {
    Br1,
    Eun1,
    Euw1,
    Jp1,
    Kr,
    La1,
    La2,
    #[default]
    Na1,
    Oc1,
    Tr1,
    Ru,
    Sg2,
    Tw2,
    Vn2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionalRoute {
    Americas,
    Asia,
    Europe,
    Sea,
}

impl Platform {
    pub fn host(self) -> &'static str {
        match self {
            Self::Br1 => "br1.api.riotgames.com",
            Self::Eun1 => "eun1.api.riotgames.com",
            Self::Euw1 => "euw1.api.riotgames.com",
            Self::Jp1 => "jp1.api.riotgames.com",
            Self::Kr => "kr.api.riotgames.com",
            Self::La1 => "la1.api.riotgames.com",
            Self::La2 => "la2.api.riotgames.com",
            Self::Na1 => "na1.api.riotgames.com",
            Self::Oc1 => "oc1.api.riotgames.com",
            Self::Tr1 => "tr1.api.riotgames.com",
            Self::Ru => "ru.api.riotgames.com",
            Self::Sg2 => "sg2.api.riotgames.com",
            Self::Tw2 => "tw2.api.riotgames.com",
            Self::Vn2 => "vn2.api.riotgames.com",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Br1 => "BR1",
            Self::Eun1 => "EUN1",
            Self::Euw1 => "EUW1",
            Self::Jp1 => "JP1",
            Self::Kr => "KR",
            Self::La1 => "LA1",
            Self::La2 => "LA2",
            Self::Na1 => "NA1",
            Self::Oc1 => "OC1",
            Self::Tr1 => "TR1",
            Self::Ru => "RU",
            Self::Sg2 => "SG2",
            Self::Tw2 => "TW2",
            Self::Vn2 => "VN2",
        }
    }

    pub fn regional(self) -> RegionalRoute {
        match self {
            Self::Na1 | Self::Br1 | Self::La1 | Self::La2 => RegionalRoute::Americas,
            Self::Kr | Self::Jp1 => RegionalRoute::Asia,
            Self::Eun1 | Self::Euw1 | Self::Tr1 | Self::Ru => RegionalRoute::Europe,
            Self::Oc1 | Self::Sg2 | Self::Tw2 | Self::Vn2 => RegionalRoute::Sea,
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match normalize_region(value).as_str() {
            "BR" | "BR1" | "BRAZIL" => Ok(Self::Br1),
            "EUNE" | "EUN1" => Ok(Self::Eun1),
            "EUW" | "EUW1" | "EUROPE WEST" => Ok(Self::Euw1),
            "JP" | "JP1" | "JAPAN" => Ok(Self::Jp1),
            "KR" | "KOREA" => Ok(Self::Kr),
            "LAN" | "LA1" => Ok(Self::La1),
            "LAS" | "LA2" => Ok(Self::La2),
            "NA" | "NA1" | "NORTH AMERICA" | "NORTHAMERICA" => Ok(Self::Na1),
            "OCE" | "OC1" | "OCEANIA" => Ok(Self::Oc1),
            "TR" | "TR1" | "TURKEY" => Ok(Self::Tr1),
            "RU" | "RUSSIA" => Ok(Self::Ru),
            "SG" | "SG2" | "SEA" | "SINGAPORE" => Ok(Self::Sg2),
            "TW" | "TW2" | "TAIWAN" => Ok(Self::Tw2),
            "VN" | "VN2" | "VIETNAM" => Ok(Self::Vn2),
            other => Err(ApiError::message(format!("unsupported region {other}"))),
        }
    }
}

impl RegionalRoute {
    pub fn host(self) -> &'static str {
        match self {
            Self::Americas => "americas.api.riotgames.com",
            Self::Asia => "asia.api.riotgames.com",
            Self::Europe => "europe.api.riotgames.com",
            Self::Sea => "sea.api.riotgames.com",
        }
    }
}

fn normalize_region(value: &str) -> String {
    value.trim().to_ascii_uppercase().replace('_', " ")
}

pub fn platform_from_env() -> Platform {
    std::env::var("LOL_REGION")
        .ok()
        .and_then(|value| Platform::parse(&value).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_north_america_to_na1_and_americas() {
        let platform = Platform::parse("North America").unwrap();
        assert_eq!(platform, Platform::Na1);
        assert_eq!(platform.regional(), RegionalRoute::Americas);
        assert_eq!(platform.host(), "na1.api.riotgames.com");
    }
}
