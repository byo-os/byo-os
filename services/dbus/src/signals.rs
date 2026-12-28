//! Signals of other programs, which are taken from the connection as they come.
//!
//! The connection waits when a [`MessageStream`] is full, also for the answers behind the signals. So a program that
//! sends many of them before it answers would stop everything here, if whoever has the stream waits for that answer.

use futures_util::StreamExt;
use tokio::sync::mpsc;
use zbus::{Connection, MatchRule, Message, MessageStream};

pub async fn signals(
    rule: MatchRule<'_>,
    connection: &Connection,
) -> zbus::Result<mpsc::UnboundedReceiver<Message>> {
    let mut stream = MessageStream::for_match_rule(rule.to_owned(), connection, None).await?;
    let (sender, receiver) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = sender.closed() => return,
                message = stream.next() => match message {
                    // Nobody wants them any more, which ends it above.
                    Some(Ok(message)) => sender.send(message).unwrap_or_default(),
                    _ => return,
                },
            }
        }
    });
    Ok(receiver)
}
