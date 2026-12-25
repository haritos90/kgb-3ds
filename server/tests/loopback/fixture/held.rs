//! An install held open by its client.

use super::{Client, Fixture};

/// An install that runs until its client sends the rest.
pub struct Held {
    pub client: Client,
    rest: Vec<u8>,
}
impl Held {
    pub fn install(fixture: &Fixture, name: &str, package: &[u8]) -> Held {
        let (mut client, (sent, rest)) = (fixture.connect(), package.split_at(package.len() / 2));
        let length = package.len();
        let head = format!("PUT /:api/install/{name} HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\n\r\n");
        client.send(head.as_bytes());
        client.send(sent);
        Held { client, rest: rest.to_vec() }
    }
    /// Sends the rest; the reply's status.
    pub fn finish(mut self) -> u16 {
        self.client.send(&self.rest);
        self.client.response(false).status
    }
}
