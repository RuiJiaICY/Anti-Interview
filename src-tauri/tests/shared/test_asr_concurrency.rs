//! Regression test for the `audio_toggle` deadlock surfaced 2026-05-06.
//!
//! Before the fix, `audio_toggle` wrapped the session in
//! `Arc<Mutex<Box<dyn AsrSession>>>`, and the events forwarder task acquired
//! the mutex *across* `recv_event().await`. Because `recv_event` only returns
//! when the server pushes a frame, the lock was held for many seconds. The
//! PCM forwarder task — which also needs the session lock to call `send_pcm`
//! — was starved, so PCM never reached the WebSocket. Doubao closed the
//! session after 8 s with error 45000081 ("Timeout waiting next packet").
//!
//! Contract enforced here: every `AsrSession` exposes a `pcm_sender()` that
//! returns a cheap-clone `mpsc::Sender<Vec<i16>>` independent of any session
//! lock or `recv_event` state. Sending through it must always make progress
//! while a separate task is awaiting `recv_event`.

#![cfg(feature = "shared")]

use std::time::Duration;

use anti_interview_lib::audio::providers::volcano_ark::VolcanoArkSession;
use anti_interview_lib::audio::{AsrEvent, AsrSession};
use tokio::sync::mpsc;

#[tokio::test]
async fn pcm_sender_unblocked_by_pending_recv_event() {
    // Hand-build a VolcanoArkSession with mock channels — bypasses real WSS so
    // we can exercise the trait's concurrency contract in isolation.
    let (writer_pcm_tx, mut writer_pcm_rx) = mpsc::channel::<Vec<i16>>(32);
    let (_unused_event_tx, event_rx) = mpsc::channel::<AsrEvent>(8);
    let mut session: Box<dyn AsrSession> =
        Box::new(VolcanoArkSession::new_for_test(writer_pcm_tx, event_rx));

    // Cheap-clone sender that must NOT serialize against `recv_event`.
    let pcm_sender = session.pcm_sender();

    // Spawn a task that owns the session and blocks on `recv_event`. Since
    // `_unused_event_tx` is never used to send, this awaits forever — exactly
    // the state the real `events_forwarder` is in while waiting for the
    // server's next FULL_SERVER_RESPONSE frame.
    let events_task = tokio::spawn(async move {
        let _ = session.recv_event().await;
    });

    // Give the events task a head start to enter the await.
    tokio::time::sleep(Duration::from_millis(20)).await;

    // Push three PCM chunks via the cheap-clone sender. Each must arrive at
    // the writer's pcm_rx within 200 ms — proves the PCM path does not
    // serialize against the events task.
    pcm_sender.send(vec![1i16, 2, 3]).await.expect("send 1");
    pcm_sender.send(vec![4i16, 5, 6]).await.expect("send 2");
    pcm_sender.send(vec![7i16, 8, 9]).await.expect("send 3");

    let drained = tokio::time::timeout(Duration::from_millis(200), async {
        (
            writer_pcm_rx.recv().await,
            writer_pcm_rx.recv().await,
            writer_pcm_rx.recv().await,
        )
    })
    .await
    .expect("writer pcm_rx did not receive 3 chunks within 200 ms — PCM path is blocked");

    assert_eq!(drained.0.unwrap(), vec![1, 2, 3]);
    assert_eq!(drained.1.unwrap(), vec![4, 5, 6]);
    assert_eq!(drained.2.unwrap(), vec![7, 8, 9]);

    events_task.abort();
}
