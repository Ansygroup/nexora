//! Event bus (02 §7): transactional outbox -> Redis Stream -> consumer groups.
pub mod consumer;
pub mod outbox;
pub mod relay;
pub mod topics;

pub use outbox::enqueue;
pub use topics::Topic;

/// Message shape in Redis: {event_id, topic, tenant_id, aggregate_type, aggregate_id, schema_version, payload, created_at}
pub type Event = nexora_types::EventEnvelope;
