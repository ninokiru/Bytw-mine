//! Server browser for Horizon Offline.
//! Store and manage Minecraft server connections.

use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::{SocketAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const SERVERS_FILE: &str = "servers.json";

/// A Minecraft server entry
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Server {
    /// Unique ID
    pub id: String,
    /// Display name
    pub name: String,
    /// Server address (host:port)
    pub address: String,
    /// Optional description
    pub description: Option<String>,
    /// Is favorite
    #[serde(default)]
    pub favorite: bool,
    /// Last ping time in ms
    #[serde(default)]
    pub last_ping: Option<u64>,
    /// Last seen online
    #[serde(default)]
    pub last_seen: Option<u64>,
    /// Version (if known)
    pub version: Option<String>,
    /// Players online/max
    pub players: Option<String>,
}

impl Server {
    pub fn new(id: String, name: String, address: String) -> Self {
        Self {
            id,
            name,
            address,
            description: None,
            favorite: false,
            last_ping: None,
            last_seen: None,
            version: None,
            players: None,
        }
    }

    pub fn validate_id(id: &str) -> bool {
        !id.is_empty()
            && id.len() <= 32
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }

    pub fn validate_address(addr: &str) -> bool {
        // Basic validation: host:port or just host (default port 25565)
        addr.split(':').count() <= 2 && !addr.is_empty()
    }

    /// Resolve address to SocketAddr
    pub fn resolve(&self) -> Result<SocketAddr, String> {
        let addr = if self.address.contains(':') {
            self.address.clone()
        } else {
            format!("{}:25565", self.address)
        };
        addr.to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or("Failed to resolve address".into())
    }

    /// Ping server (TCP connection test)
    pub fn ping(&mut self) -> Result<u64, String> {
        let addr = self.resolve()?;
        let start = Instant::now();
        match std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
            Ok(_) => {
                let elapsed = start.elapsed().as_millis() as u64;
                self.last_ping = Some(elapsed);
                self.last_seen = Some(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0),
                );
                Ok(elapsed)
            }
            Err(e) => {
                self.last_ping = None;
                Err(e.to_string())
            }
        }
    }
}

/// Server list container
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ServerList {
    servers: Vec<Server>,
}

impl ServerList {
    pub fn load(root: &Path) -> Self {
        let path = root.join(SERVERS_FILE);
        if let Ok(content) = fs::read_to_string(&path) {
            if let Ok(list) = serde_json::from_str::<ServerList>(&content) {
                return list;
            }
        }
        Self::default()
    }

    pub fn save(&self, root: &Path) -> Result<(), String> {
        let path = root.join(SERVERS_FILE);
        let content = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, content).map_err(|e| e.to_string())
    }

    pub fn list(&self) -> &[Server] {
        &self.servers
    }

    pub fn get(&self, id: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Server> {
        self.servers.iter_mut().find(|s| s.id == id)
    }

    pub fn add(&mut self, server: Server) -> Result<(), String> {
        if !Server::validate_id(&server.id) {
            return Err("Invalid server ID".into());
        }
        if !Server::validate_address(&server.address) {
            return Err("Invalid address format".into());
        }
        if self.servers.iter().any(|s| s.id == server.id) {
            return Err("Server ID already exists".into());
        }
        self.servers.push(server);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let idx = self.servers.iter().position(|s| s.id == id).ok_or("Server not found")?;
        self.servers.remove(idx);
        Ok(())
    }

    pub fn toggle_favorite(&mut self, id: &str) -> Result<(), String> {
        let server = self.get_mut(id).ok_or("Server not found")?;
        server.favorite = !server.favorite;
        Ok(())
    }

    /// Ping all servers (sequential)
    pub fn ping_all(&mut self) -> Vec<(String, Result<u64, String>)> {
        self.servers.iter_mut()
            .map(|s| (s.id.clone(), s.ping()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_validation() {
        assert!(Server::validate_id("myserver"));
        assert!(Server::validate_id("my-server_1"));
        assert!(!Server::validate_id(""));
        assert!(!Server::validate_id("a".repeat(33)));
        assert!(!Server::validate_id("invalid@id"));

        assert!(Server::validate_address("localhost"));
        assert!(Server::validate_address("localhost:25565"));
        assert!(Server::validate_address("example.com:25565"));
        assert!(!Server::validate_address(""));
    }

    #[test]
    fn server_list_crud() {
        let dir = std::env::temp_dir().join(format!("horizon-servers-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let mut list = ServerList::load(&dir);
        assert_eq!(list.list().len(), 0);

        let s = Server::new("s1".into(), "My Server".into(), "localhost:25565".into());
        list.add(s).unwrap();
        assert_eq!(list.list().len(), 1);

        list.remove("s1").unwrap();
        assert_eq!(list.list().len(), 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn server_list_persist() {
        let dir = std::env::temp_dir().join(format!("horizon-servers-persist-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let mut list = ServerList::load(&dir);
        list.add(Server::new("s1".into(), "Server 1".into(), "localhost:25565".into())).unwrap();
        list.save(&dir).unwrap();

        let loaded = ServerList::load(&dir);
        assert_eq!(loaded.list().len(), 1);
        assert_eq!(loaded.list()[0].name, "Server 1");

        let _ = fs::remove_dir_all(&dir);
    }
}