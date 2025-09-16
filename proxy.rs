use std::collections::HashMap;

use anyhow::Context;
use chrono::NaiveDateTime;
use reqwest::{Client, Url};
use serde::{de, Deserialize, Deserializer};
use serde_json::Value;
use serde_with::serde_as;
use thiserror::Error;


#[derive(Clone)]
pub struct ApiClient {
        base_url: Url,
        client: Client,
}

#[serde_as]
#[derive(Debug, Deserialize)]
pub struct ProxyData {
        pub id: String,
        pub ip: String,
        #[serde(deserialize_with = "version_from_str")]
        pub version: Version,
        pub host: String,
        pub port: String,
        pub user: String,
        pub pass: String,
        #[serde(rename = "type", deserialize_with = "kind_from_str")]
        pub kind: Kind,
        pub country: String,
        #[serde(deserialize_with = "naive_dt_from_str")]
        pub date: NaiveDateTime,
        #[serde(rename = "date_end", deserialize_with = "naive_dt_from_str")]
        pub date_end: NaiveDateTime,
        #[serde(deserialize_with = "bool_from_str")]
        pub active: bool,
}

#[serde_as]
#[derive(Debug, Deserialize)]
pub struct ProlongResult {
        pub id: String,
        #[serde(deserialize_with = "naive_dt_from_str")]
        pub date_end: NaiveDateTime,
}

#[derive(Debug, Error)]
pub enum ApiError {
        #[error("Api returned error status: {error_id} - {error}")]
        ApiStatusError {
                error_id: i64,
                error: String,
        },
        #[error("Reqwest build or send error: {0}")]
        ReqwestError(#[from] reqwest::Error),
        #[error("Url parse error: {0}")]
        UrlParseError(#[from] url::ParseError),
        #[error("Json parse error: {0}")]
        JsonParseError(#[from] serde_json::Error),
        #[error("Other error: {0}")]
        Other(String)
}

#[derive(Debug)]
pub enum Version {
        IPv4,
        IPv6,
        IPv4Shared,
}

#[derive(Debug)]
pub enum Kind {
        Https,
        Socks5
}

pub enum ProxyState {
        Active,
        Expired,
        Expiring,
}

impl From<anyhow::Error> for ApiError {
    fn from(value: anyhow::Error) -> Self {
        ApiError::Other(value.to_string())
    }
}

fn version_from_str<'de, D>(de: D) -> anyhow::Result<Version, D::Error>
where D: Deserializer<'de>
{
        let s = String::deserialize(de)?;
        match s.as_str() {
                "6" => Ok(Version::IPv6),
                "4" => Ok(Version::IPv4),
                "3" => Ok(Version::IPv4Shared),
                other => Err(de::Error::custom(format!("unknown version: {other}")))
        } 
}

fn kind_from_str<'de, D>(de: D) -> anyhow::Result<Kind, D::Error> 
where D: Deserializer<'de>
{
        let s = String::deserialize(de)?;
        match s.as_str() {
                "http" => Ok(Kind::Https),
                "socks" => Ok(Kind::Socks5),
                other => Err(de::Error::custom(format!("unknown kind: {other}")))
        }
}

fn naive_dt_from_str<'de, D>(de: D) -> anyhow::Result<NaiveDateTime, D::Error>
where D: Deserializer<'de>
{
        let s = String::deserialize(de)?;
        NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S")
                .map_err(de::Error::custom)
}

fn bool_from_str<'de, D>(de: D) -> anyhow::Result<bool, D::Error>
where D: Deserializer<'de>
{
        let s: String = String::deserialize(de)?;
        match s.as_str() {
                "1" => Ok(true),
                "0" => Ok(false),
                other => Err(de::Error::custom(format!("unknown status: {other}")))
        }
}

pub fn return_api_error<T>(json: &Value) -> anyhow::Result<T, ApiError> {
        let error_id = json.get("error_id")
                .and_then(Value::as_i64)
                .unwrap_or(-1);

        let error = json.get("error")
                .and_then(Value::as_str)
                .unwrap_or("Unknown error")
                .to_string();

        Err(ApiError::ApiStatusError { error_id, error })
}

impl ApiClient {
        pub fn new(api_base_url: &str) -> anyhow::Result<Self> {
                let base_url = Url::parse(api_base_url)?;
                let client  = Client::builder()
                        .build()?;

                Ok(ApiClient { base_url, client })
        }

        pub async fn get_api_connection(&self, api_token: &str) -> anyhow::Result<(String, Option<String>, Option<f64>, Option<String>), ApiError> {
                let url = self.base_url.join(api_token)?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();

                if status == "yes" {
                        let user_id = json.get("user_id")
                                .and_then(Value::as_str)
                                .map(|s| s.to_string());

                        let balance = json.get("balance")
                                .and_then(Value::as_str)
                                .and_then(|s| s.parse::<f64>().ok());

                        let currency = json.get("currency")
                                .and_then(Value::as_str)
                                .map(|s| s.to_string());
                        
                        Ok((status, user_id, balance, currency))
                }
                else {
                        return_api_error(&json)
                }
        }

        pub async fn getprice(&self, api_token: &str, count: i32, period: i32, version: Option<Version>) -> anyhow::Result<(Option<f64>, Option<f64>), ApiError> {
                let ver = match version {
                        Some(Version::IPv4) => "4",
                        Some(Version::IPv4Shared) => "3",
                        Some(Version::IPv6) => "6",
                        None => "4",
                };

                let url = self.base_url
                        .join(format!("{api_token}/getprice?count={count}&period={period}&version={ver}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;

                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();

                if status == "yes" {
                        let price = json.get("price")
                                .and_then(Value::as_str)
                                .and_then(|s| s.parse::<f64>().ok());

                        let price_single = json.get("price_single")
                                .and_then(Value::as_str)
                                .and_then(|s| s.parse::<f64>().ok());

                        Ok((price, price_single))
                }
                else {
                        return_api_error(&json)
                }
        }

        pub async fn getcount(&self, api_token: &str, country: &str, version: Option<Version>) -> anyhow::Result<Option<i64>, ApiError> {
                let ver = match version {
                        Some(Version::IPv4) => "4",
                        Some(Version::IPv4Shared) => "3",
                        Some(Version::IPv6) => "6",
                        None => "4",
                };

                let url = self.base_url
                        .join(format!("{api_token}/getcount?country={country}&version={ver}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();


                if status == "yes" {
                        let count = json.get("count")
                                .and_then(Value::as_str)
                                .and_then(|s| s.parse::<i64>().ok());

                        Ok(count)
                }
                else {
                        return_api_error(&json)
                }
        }

        pub async fn getcountry(&self, api_token: &str, version: Option<Version>) -> anyhow::Result<Option<Vec<String>>, ApiError> {
                let ver = match version {
                        Some(Version::IPv4) => "4",
                        Some(Version::IPv4Shared) => "3",
                        Some(Version::IPv6) => "6",
                        None => "4",
                };

                let url = self.base_url
                        .join(format!("{api_token}/getcountry?version={ver}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();

                if status == "yes" {
                        let list = json.get("list")
                                .and_then(Value::as_array)
                                .map(|arr| {
                                        arr.iter()
                                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                                .collect::<Vec<String>>()
                                });
                        
                        Ok(list)
                }
                else {
                        return_api_error(&json)
                }
        }

        pub async fn getproxy(&self, api_token: &str, proxy_state: Option<ProxyState>) -> anyhow::Result<Option<HashMap<String, ProxyData>>, ApiError> {
                let state = match proxy_state {
                        Some(ProxyState::Active) => "active",
                        Some(ProxyState::Expired) => "expired",
                        Some(ProxyState::Expiring) => "expiring",
                        None => "all",
                };

                let url = self.base_url
                        .join(format!("{api_token}/getproxy?state={state}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();

                if status == "yes" {
                        let list = json.get("list")
                                .and_then(Value::as_object)
                                .map(|obj| {
                                        obj.iter()
                                                .filter_map(|(k, v)| {
                                                        serde_json::from_value::<ProxyData>(v.clone())
                                                                .ok()
                                                                .map(|pd| (k.clone(), pd))
                                                })
                                                .collect::<HashMap<String, ProxyData>>()
                                });
                        
                        Ok(list)
                }
                else {
                        return_api_error(&json)
                }

        }

        pub async fn settype(&self, api_token: &str, ids: &str, kind: Kind) -> anyhow::Result<(), ApiError> {
                let proxy_type = match kind {
                        Kind::Https => "http",
                        Kind::Socks5 => "socks",
                        _ => { return Err(ApiError::Other(format!("unknown kind"))) }
                };

                let url = self.base_url
                        .join(format!("{api_token}/settype?ids={ids}&type={proxy_type}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                if status == "yes" {
                        Ok(())
                }
                else {
                        return_api_error(&json)
                }
                
        }

        pub async fn buy(
                &self, 
                api_token: &str,
                count: i32, 
                period: i32, 
                country: &str, 
                version: Option<Version>, 
                kind: Option<Kind>
        ) -> anyhow::Result<Option<HashMap<String, ProxyData>>, ApiError> {

                let proxy_type = match kind {
                        Some(Kind::Https) => "http",
                        Some(Kind::Socks5) => "socks",
                        None => "http",
                };

                let ver = match version {
                        Some(Version::IPv4) => "4",
                        Some(Version::IPv4Shared) => "3",
                        Some(Version::IPv6) => "6",
                        None => "4",
                };

                let url = self.base_url
                        .join(format!("{api_token}/buy?count={count}&period={period}&country={country}&version={ver}&type={proxy_type}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                if status == "yes" {
                        let country = json.get("country")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();

                        let list = json.get("list")
                                .and_then(Value::as_object)
                                .map(|obj| {
                                        obj.iter()
                                                .filter_map(|(k, v)| {
                                                        let mut vv = v.clone();
                                                        if let Value::Object(ref mut m) = vv {
                                                                m.entry("country".to_string())
                                                                        .or_insert(Value::String(country.clone()));
                                                        }

                                                        serde_json::from_value::<ProxyData>(vv)
                                                                .ok()
                                                                .map(|pd| (k.clone(), pd))
                                                })
                                                .collect::<HashMap<String, ProxyData>>()
                                });

                        Ok(list)
                }
                else {
                        return_api_error(&json)
                }
        }

        pub async fn prolong(&self, api_token: &str, period: i32, ids: &str) -> anyhow::Result<Option<HashMap<String, ProlongResult>>, ApiError> {
                let url = self.base_url
                        .join(format!("{api_token}/prolong?ids={ids}&period={period}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();

                if status == "yes" {
                        let list = json.get("list")
                                .and_then(Value::as_object)
                                .map(|obj| {
                                        obj.iter()
                                                .filter_map(|(k, v)| {
                                                        serde_json::from_value::<ProlongResult>(v.clone())
                                                                .ok()
                                                                .map(|pr| (k.clone(), pr))
                                                })
                                        .collect::<HashMap<String, ProlongResult>>()
                                });
                        Ok(list)
                }
                else {
                        return_api_error(&json)
                }
        }

        pub async fn delete(&self, api_token: &str, ids: &str) -> anyhow::Result<Option<i64>, ApiError> {
                let url = self.base_url
                        .join(format!("{api_token}/delete?ids={ids}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                if status == "yes" {
                        let count = json.get("count")
                                .and_then(Value::as_str)
                                .and_then(|s| s.parse::<i64>().ok());
                        Ok(count)
                }
                else {
                        return_api_error(&json)
                }

        }

        pub async fn check_by_id(&self, api_token: &str, proxy_id: i64) -> anyhow::Result<Option<bool>, ApiError> {
                let url = self.base_url
                        .join(format!("{api_token}/check?ids={proxy_id}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                if status == "yes" {
                        let proxy_status = json.get("proxy_status")
                                .and_then(Value::as_bool);

                        Ok(proxy_status)
                }
                else {
                        return_api_error(&json)
                }
        }

        pub async fn check_by_proxy(&self, api_token: &str, proxy_str: &str) -> anyhow::Result<Option<bool>, ApiError> {
                let url = self.base_url
                        .join(format!("{api_token}/check?proxy={proxy_str}").as_str())?;
                let resp = self.client.get(url).send().await?;
                let json = resp
                        .json::<Value>()
                        .await
                        .context("Failed to parse response json")?;
                let status = json.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                if status == "yes" {
                        let proxy_status = json.get("proxy_status")
                                .and_then(Value::as_bool);

                        Ok(proxy_status)
                }
                else {
                        return_api_error(&json)
                }
        }

}

