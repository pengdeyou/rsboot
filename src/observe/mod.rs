//! 链路追踪内核 ✓ —— 行为规范 T01~T20 ✓。
//!
//! 与 Go / Java / PHP / Python **同口径** ✓（家族规范 `TRACE-BEHAVIOR.md` ✓）。
//!
//! **零依赖** ✓ —— 不引 opentelemetry ✓

pub mod baggage;
pub mod span;
pub mod trace_context;
pub mod tracer;

pub use baggage::{Baggage, BAGGAGE_HEADER};
pub use span::{Span, STATUS_ERROR, STATUS_OK, STATUS_UNSET};
pub use trace_context::{new_span_id, new_trace_id, TraceContext, FLAGS_SAMPLED, TRACE_HEADER};
pub use tracer::Tracer;
