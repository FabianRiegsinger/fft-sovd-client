//! The HTTP client and its builder.

use std::time::Duration;

use reqwest::header::{HeaderValue, ACCEPT, AUTHORIZATION};
use serde::de::DeserializeOwned;
use url::Url;

use crate::entity::EntityRef;
use crate::error::{Error, Result};
use crate::models::{
    Collection, DataCategory, DataCategoryInfo, DataGroup, DataMetadata, DataValue,
    EntityCapabilities, EntityReference, Fault, FaultDetail, GenericError, SovdInfo, VersionInfo,
};
use crate::query::{DataQuery, FaultQuery};

/// Typed client for one SOVD API version on one server.
///
/// The client is bound to a versioned base URI, such as
/// `http://localhost:7690/sovd/v1`. Use [`SovdClient::discover`] to start
/// from the unversioned server root (`http://localhost:7690/sovd`) and let
/// `version-info` pick the base URI.
///
/// Cloning is cheap: clones share the connection pool.
#[derive(Debug, Clone)]
pub struct SovdClient {
    http: reqwest::Client,
    /// Versioned base URI, always ending in `/` so joins append.
    base: Url,
    bearer: Option<HeaderValue>,
    timeout: Option<Duration>,
}

/// Builder for [`SovdClient`].
#[derive(Debug, Default)]
pub struct SovdClientBuilder {
    base_url: Option<String>,
    bearer_token: Option<String>,
    timeout: Option<Duration>,
    http: Option<reqwest::Client>,
}

impl SovdClientBuilder {
    /// Versioned base URI of the SOVD API, e.g. `http://localhost:7690/sovd/v1`.
    #[must_use]
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Sends `Authorization: Bearer <token>` with every request.
    #[must_use]
    pub fn bearer_token(mut self, token: impl Into<String>) -> Self {
        self.bearer_token = Some(token.into());
        self
    }

    /// Per-request timeout. Without one, requests have no deadline.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Uses a preconfigured `reqwest::Client` (custom TLS roots, client
    /// certificates, proxies). The builder's timeout still applies per request.
    #[must_use]
    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.http = Some(client);
        self
    }

    /// Builds the client.
    ///
    /// # Errors
    /// [`Error::InvalidUrl`] if no base URL was set, it does not parse, or it
    /// cannot carry a path (e.g. `mailto:`); also for a token that is not a
    /// valid header value.
    pub fn build(self) -> Result<SovdClient> {
        let raw = self.base_url.ok_or_else(|| Error::InvalidUrl {
            url: String::new(),
            reason: "no base URL set".into(),
        })?;
        let base = parse_base(&raw)?;
        let bearer = self
            .bearer_token
            .map(|t| {
                HeaderValue::from_str(&format!("Bearer {t}")).map(|mut v| {
                    v.set_sensitive(true);
                    v
                })
            })
            .transpose()
            .map_err(|e| Error::InvalidUrl {
                url: raw.clone(),
                reason: format!("bearer token is not a valid header value: {e}"),
            })?;
        Ok(SovdClient {
            http: self.http.unwrap_or_default(),
            base,
            bearer,
            timeout: self.timeout,
        })
    }
}

impl SovdClient {
    /// Client for the versioned base URI `base_url`, with default settings.
    ///
    /// # Errors
    /// [`Error::InvalidUrl`] if `base_url` is not a usable HTTP(S) URL.
    pub fn new(base_url: &str) -> Result<Self> {
        Self::builder().base_url(base_url).build()
    }

    /// Starts a [`SovdClientBuilder`].
    #[must_use]
    pub fn builder() -> SovdClientBuilder {
        SovdClientBuilder::default()
    }

    /// Reads `{root}/version-info` and returns a client for the first SOVD
    /// version the server offers. `root` is the unversioned server root,
    /// e.g. `http://localhost:7690/sovd`.
    ///
    /// The builder's base URL is ignored; its token, timeout and HTTP client
    /// are kept.
    ///
    /// # Errors
    /// Any request error, or [`Error::NoMatchingVersion`] if the list is empty.
    pub async fn discover(root: &str, builder: SovdClientBuilder) -> Result<Self> {
        Self::discover_with(root, builder, |_| true).await
    }

    /// Like [`SovdClient::discover`], but takes the first version `accept`
    /// returns `true` for.
    ///
    /// # Errors
    /// Any request error, or [`Error::NoMatchingVersion`].
    pub async fn discover_with(
        root: &str,
        builder: SovdClientBuilder,
        accept: impl Fn(&SovdInfo) -> bool,
    ) -> Result<Self> {
        // A throwaway client on the root, sharing transport settings.
        let probe = SovdClientBuilder {
            base_url: Some(root.to_owned()),
            bearer_token: builder.bearer_token.clone(),
            timeout: builder.timeout,
            http: builder.http.clone(),
        }
        .build()?;
        let info: VersionInfo = probe.get(&probe.url(&["version-info"])?, &[]).await?;
        let chosen =
            info.sovd_info
                .iter()
                .find(|i| accept(i))
                .ok_or_else(|| Error::NoMatchingVersion {
                    offered: info.sovd_info.iter().map(|i| i.version.clone()).collect(),
                })?;
        SovdClientBuilder {
            base_url: Some(chosen.base_uri.clone()),
            ..builder
        }
        .build()
    }

    /// The versioned base URI this client talks to.
    #[must_use]
    pub fn base_url(&self) -> &Url {
        &self.base
    }

    // ------------------------------------------------------------- discovery

    /// `GET {root}/version-info`, where the root is the base URI without its
    /// last path segment (`.../sovd/v1` -> `.../sovd`). That is how OpenSOVD
    /// lays out its paths; other servers may differ (GUESS, not from the
    /// standard text).
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn version_info(&self) -> Result<VersionInfo> {
        let url = self
            .base
            .join("../version-info")
            .map_err(|e| Error::InvalidUrl {
                url: self.base.to_string(),
                reason: e.to_string(),
            })?;
        self.get(&url, &[]).await
    }

    /// `GET /`: what the server root offers (components, apps, areas, updates).
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn server_capabilities(&self) -> Result<EntityCapabilities> {
        self.get(&self.url(&[])?, &[]).await
    }

    /// `GET /components`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn list_components(&self) -> Result<Vec<EntityReference>> {
        self.list(&["components"], &[]).await
    }

    /// `GET /apps`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn list_apps(&self) -> Result<Vec<EntityReference>> {
        self.list(&["apps"], &[]).await
    }

    /// `GET /areas`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn list_areas(&self) -> Result<Vec<EntityReference>> {
        self.list(&["areas"], &[]).await
    }

    /// `GET /components?tags=..`: components carrying any of `tags`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn list_components_tagged(&self, tags: &[&str]) -> Result<Vec<EntityReference>> {
        let query: Vec<(&str, &str)> = tags.iter().map(|t| ("tags", *t)).collect();
        self.list(&["components"], &query).await
    }

    /// `GET /{kind}/{id}`: capabilities of one entity.
    ///
    /// # Errors
    /// Request, status or decode errors; a 404 for an unknown entity.
    pub async fn entity(&self, entity: &EntityRef) -> Result<EntityCapabilities> {
        self.get(&self.url(&entity.segments())?, &[]).await
    }

    /// `GET /components/{id}/subcomponents`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn subcomponents(&self, component: &EntityRef) -> Result<Vec<EntityReference>> {
        self.list(&with(component, &["subcomponents"]), &[]).await
    }

    /// `GET /components/{id}/hosts`: apps running on a component.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn hosts(&self, component: &EntityRef) -> Result<Vec<EntityReference>> {
        self.list(&with(component, &["hosts"]), &[]).await
    }

    /// `GET /areas/{id}/contains`: entities in an area.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn contains(&self, area: &EntityRef) -> Result<Vec<EntityReference>> {
        self.list(&with(area, &["contains"]), &[]).await
    }

    // ------------------------------------------------------------------ data

    /// `GET /{entity}/data`: the data resources an entity offers.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn list_data(
        &self,
        entity: &EntityRef,
        query: &DataQuery,
    ) -> Result<Vec<DataMetadata>> {
        self.list(&with(entity, &["data"]), &query.pairs()).await
    }

    /// `GET /{entity}/data/{data_id}`: the current value of one resource.
    ///
    /// # Errors
    /// Request, status or decode errors; a 404 for an unknown resource.
    pub async fn read_data(&self, entity: &EntityRef, data_id: &str) -> Result<DataValue> {
        self.get(&self.url(&with(entity, &["data", data_id]))?, &[])
            .await
    }

    /// Like [`SovdClient::read_data`], with the value's JSON schema included.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn read_data_with_schema(
        &self,
        entity: &EntityRef,
        data_id: &str,
    ) -> Result<DataValue> {
        self.get(
            &self.url(&with(entity, &["data", data_id]))?,
            &[("include-schema", "true")],
        )
        .await
    }

    /// `GET /{entity}/data-categories`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn data_categories(&self, entity: &EntityRef) -> Result<Vec<DataCategoryInfo>> {
        self.list(&with(entity, &["data-categories"]), &[]).await
    }

    /// `GET /{entity}/data-groups`, optionally for one category.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn data_groups(
        &self,
        entity: &EntityRef,
        category: Option<&DataCategory>,
    ) -> Result<Vec<DataGroup>> {
        let query: Vec<(&str, &str)> = category
            .map(|c| ("category", c.as_str()))
            .into_iter()
            .collect();
        self.list(&with(entity, &["data-groups"]), &query).await
    }

    // ---------------------------------------------------------------- faults

    /// `GET /{entity}/faults`.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn list_faults(&self, entity: &EntityRef, query: &FaultQuery) -> Result<Vec<Fault>> {
        let pairs = query.pairs();
        let borrowed: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        self.list(&with(entity, &["faults"]), &borrowed).await
    }

    /// `GET /{entity}/faults/{code}`: one fault with its environment data.
    ///
    /// # Errors
    /// Request, status or decode errors; a 404 for an unknown fault code.
    pub async fn get_fault(&self, entity: &EntityRef, code: &str) -> Result<FaultDetail> {
        self.get(&self.url(&with(entity, &["faults", code]))?, &[])
            .await
    }

    /// `DELETE /{entity}/faults`: clears every fault of the entity, or only
    /// those in `scope`.
    ///
    /// # Errors
    /// Request or status errors, e.g. 501 when the server cannot clear faults.
    pub async fn clear_faults(&self, entity: &EntityRef, scope: Option<&str>) -> Result<()> {
        let mut req = self.request(
            reqwest::Method::DELETE,
            self.url(&with(entity, &["faults"]))?,
        );
        if let Some(scope) = scope {
            req = req.query(&[("scope", scope)]);
        }
        self.send_empty(req).await
    }

    /// `DELETE /{entity}/faults/{code}`: clears one fault.
    ///
    /// # Errors
    /// Request or status errors; a 404 for an unknown fault code.
    pub async fn clear_fault(&self, entity: &EntityRef, code: &str) -> Result<()> {
        let url = self.url(&with(entity, &["faults", code]))?;
        self.send_empty(self.request(reqwest::Method::DELETE, url))
            .await
    }

    // ---------------------------------------------------------- escape hatch

    /// `GET` any path below the base URI and decode it as `T`. Path segments
    /// are percent-encoded one by one. For resources this crate does not
    /// model yet.
    ///
    /// # Errors
    /// Request, status or decode errors.
    pub async fn get_json<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T> {
        self.get(&self.url(segments)?, query).await
    }

    // ------------------------------------------------------------- internals

    /// Base URI plus percent-encoded path segments.
    pub(crate) fn url(&self, segments: &[&str]) -> Result<Url> {
        let mut url = self.base.clone();
        {
            let mut path = url.path_segments_mut().map_err(|()| Error::InvalidUrl {
                url: self.base.to_string(),
                reason: "URL cannot carry a path".into(),
            })?;
            path.pop_if_empty();
            path.extend(segments);
        }
        Ok(url)
    }

    /// Builds a request with auth and timeout applied. Other modules (e.g.
    /// updates) use this for non-GET methods.
    pub(crate) fn request(&self, method: reqwest::Method, url: Url) -> reqwest::RequestBuilder {
        let mut req = self
            .http
            .request(method, url)
            .header(ACCEPT, "application/json");
        if let Some(token) = &self.bearer {
            req = req.header(AUTHORIZATION, token.clone());
        }
        if let Some(timeout) = self.timeout {
            req = req.timeout(timeout);
        }
        req
    }

    /// Sends a request and decodes a JSON body, mapping error statuses to
    /// [`Error::Status`].
    pub(crate) async fn send_json<T: DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
    ) -> Result<T> {
        Ok(self.send_json_status(req).await?.1)
    }

    /// Like [`SovdClient::send_json`], also returning the success status
    /// (e.g. to tell `200` from `202 Accepted`).
    pub(crate) async fn send_json_status<T: DeserializeOwned>(
        &self,
        req: reqwest::RequestBuilder,
    ) -> Result<(reqwest::StatusCode, T)> {
        let resp = req.send().await.map_err(|e| self.transport(e))?;
        let status = resp.status();
        let url = resp.url().to_string();
        let bytes = resp.bytes().await.map_err(|e| self.transport(e))?;
        if !status.is_success() {
            let body = serde_json::from_slice::<GenericError>(&bytes)
                .ok()
                .map(Box::new);
            let raw = body
                .is_none()
                .then(|| String::from_utf8_lossy(&bytes).into_owned());
            return Err(Error::Status { status, body, raw });
        }
        serde_json::from_slice(&bytes)
            .map(|v| (status, v))
            .map_err(|source| Error::Decode { url, source })
    }

    /// Sends a request whose success answer has no body worth reading
    /// (`202 Accepted`, `204 No Content`), mapping error statuses to
    /// [`Error::Status`].
    pub(crate) async fn send_empty(&self, req: reqwest::RequestBuilder) -> Result<()> {
        let resp = req.send().await.map_err(|e| self.transport(e))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let bytes = resp.bytes().await.map_err(|e| self.transport(e))?;
        let body = serde_json::from_slice::<GenericError>(&bytes)
            .ok()
            .map(Box::new);
        let raw = body
            .is_none()
            .then(|| String::from_utf8_lossy(&bytes).into_owned());
        Err(Error::Status { status, body, raw })
    }

    async fn get<T: DeserializeOwned>(&self, url: &Url, query: &[(&str, &str)]) -> Result<T> {
        let mut req = self.request(reqwest::Method::GET, url.clone());
        if !query.is_empty() {
            req = req.query(query);
        }
        self.send_json(req).await
    }

    pub(crate) async fn list<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Vec<T>> {
        let coll: Collection<T> = self.get(&self.url(segments)?, query).await?;
        Ok(coll.items)
    }

    fn transport(&self, e: reqwest::Error) -> Error {
        match (e.is_timeout(), self.timeout) {
            (true, Some(d)) => Error::Timeout(d),
            _ => Error::Transport(e),
        }
    }
}

fn with<'a>(entity: &'a EntityRef, tail: &[&'a str]) -> Vec<&'a str> {
    let mut segs = entity.segments();
    segs.extend_from_slice(tail);
    segs
}

fn parse_base(raw: &str) -> Result<Url> {
    let mut url = Url::parse(raw).map_err(|e| Error::InvalidUrl {
        url: raw.to_owned(),
        reason: e.to_string(),
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::InvalidUrl {
            url: raw.to_owned(),
            reason: "scheme must be http or https".into(),
        });
    }
    // Ensure a trailing slash so `join` and segment pushes append to the path.
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    url.set_query(None);
    url.set_fragment(None);
    Ok(url)
}
