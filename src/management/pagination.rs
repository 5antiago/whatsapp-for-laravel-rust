use super::Graph;
use crate::Error;
use serde::{Deserialize, de::DeserializeOwned};
use std::collections::HashSet;

/// Opaque continuation. Never contains a provider URL.
#[derive(Clone)]
pub struct Cursor {
    value: String,
    owner: std::sync::Weak<crate::connection::Connection>,
    path: String,
    params: Vec<(String, String)>,
    direction: &'static str,
}

/// One page. Only server-advertised directions have cursors.
pub struct Page<T> {
    /// Records in server order.
    pub data: Vec<T>,
    /// Forward continuation.
    pub next: Option<Cursor>,
    /// Backward continuation.
    pub previous: Option<Cursor>,
}

#[derive(Deserialize)]
struct Collection<T> {
    data: Vec<T>,
    paging: Option<Paging>,
}
#[derive(Deserialize)]
struct Paging {
    next: Option<String>,
    previous: Option<String>,
    cursors: Option<Cursors>,
}
#[derive(Deserialize, Default)]
struct Cursors {
    after: Option<String>,
    before: Option<String>,
}

/// A lazy, connection-bound query. Each fetch performs one request.
pub struct List<'a, T> {
    graph: Graph<'a>,
    path: String,
    params: Vec<(String, String)>,
    limit: u16,
    cursor: Option<(&'static str, Cursor)>,
    bind: Option<fn(&mut T, &crate::BusinessAccountId)>,
}
impl<'a> Graph<'a> {
    pub(super) fn list<T>(self, path: &str) -> List<'a, T> {
        List {
            graph: self,
            path: path.into(),
            params: vec![],
            limit: 25,
            cursor: None,
            bind: None,
        }
    }
}
impl<T: DeserializeOwned> List<'_, T> {
    pub(super) fn bind(mut self, bind: fn(&mut T, &crate::BusinessAccountId)) -> Self {
        self.bind = Some(bind);
        self
    }
    pub(super) fn param(mut self, key: &str, value: &str) -> Self {
        self.params.retain(|(name, _)| name != key);
        self.params.push((key.into(), value.into()));
        self
    }
    /// Requests between one and 100 records per page.
    pub fn limit(mut self, size: u16) -> Self {
        self.limit = size;
        self
    }
    /// Continue forward on the same query.
    pub fn after(mut self, cursor: Cursor) -> Self {
        self.cursor = Some(("after", cursor));
        self
    }
    /// Continue backward on the same query.
    pub fn before(mut self, cursor: Cursor) -> Self {
        self.cursor = Some(("before", cursor));
        self
    }
    /// Fetches a single bounded page. Provider links only signal availability.
    pub async fn fetch(&self) -> Result<Page<T>, Error> {
        if !(1..=100).contains(&self.limit) {
            return Err(Error::Pagination);
        }
        let size = self.limit.to_string();
        let mut params: Vec<_> = self
            .params
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        params.push(("limit", &size));
        if let Some((direction, cursor)) = &self.cursor {
            if cursor.direction != *direction
                || cursor.path != self.path
                || cursor.params != self.params
                || !cursor
                    .owner
                    .ptr_eq(&std::sync::Arc::downgrade(&self.graph.0.connection))
            {
                return Err(Error::Pagination);
            }
            params.push((*direction, &cursor.value));
        }
        let mut response: Collection<T> = self.graph.get(&self.path, &params).await?;
        if response.data.len() > usize::from(self.limit) {
            return Err(Error::Pagination);
        }
        if let (Some(bind), Some(account)) = (self.bind, self.graph.0.business_account_id()) {
            for item in &mut response.data {
                bind(item, account);
            }
        }
        let mut page = Page {
            data: response.data,
            next: None,
            previous: None,
        };
        if let Some(paging) = response.paging {
            let cursors = paging.cursors.unwrap_or_default();
            let read = |link: Option<String>, cursor: Option<String>, direction: &'static str| {
                if link.is_none() {
                    return Ok(None);
                }
                let value = cursor
                    .filter(|s| {
                        !s.is_empty() && s.len() <= 4096 && !s.chars().any(char::is_control)
                    })
                    .ok_or(Error::Pagination)?;
                if self
                    .cursor
                    .as_ref()
                    .is_some_and(|(d, c)| *d == direction && value == c.value)
                {
                    return Err(Error::Pagination);
                }
                Ok(Some(Cursor {
                    value,
                    owner: std::sync::Arc::downgrade(&self.graph.0.connection),
                    path: self.path.clone(),
                    params: self.params.clone(),
                    direction,
                }))
            };
            page.next = read(paging.next, cursors.after, "after")?;
            page.previous = read(paging.previous, cursors.before, "before")?;
        }
        Ok(page)
    }
    /// Collects up to the specified record count, stopping after at most 100 requests.
    /// Returns a pagination error on a cycle or exhausted request budget.
    pub async fn collect(mut self, max: usize) -> Result<Vec<T>, Error> {
        if max > 10000 || self.cursor.as_ref().is_some_and(|(d, _)| *d == "before") {
            return Err(Error::Pagination);
        }
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        for _ in 0..100 {
            if rows.len() == max {
                return Ok(rows);
            }
            if let Some((_, c)) = &self.cursor
                && !seen.insert(c.value.clone())
            {
                return Err(Error::Pagination);
            }
            let page = self.fetch().await?;
            rows.extend(page.data.into_iter().take(max - rows.len()));
            let Some(next) = page.next else {
                return Ok(rows);
            };
            self = self.after(next);
        }
        if rows.len() == max {
            Ok(rows)
        } else {
            Err(Error::Pagination)
        }
    }
}
