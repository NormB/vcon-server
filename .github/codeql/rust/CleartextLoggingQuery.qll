/**
 * The flow of CodeQL's rust/cleartext-logging (CodeQL 2.27.6,
 * queries/security/CWE-312/CleartextLogging.ql), with `isSource` leaving
 * out `VconUuid::isExampleVconUuid`. CleartextLogging.ql reports it, and
 * .github/codeql/rust-tests holds it to its cases.
 */

import rust
import codeql.rust.dataflow.DataFlow
import codeql.rust.dataflow.TaintTracking
import codeql.rust.security.CleartextLoggingExtensions
import VconUuid

module CleartextLoggingConfig implements DataFlow::ConfigSig {
  import CleartextLogging

  predicate isSource(DataFlow::Node source) {
    source instanceof Source and not isExampleVconUuid(source)
  }

  predicate isSink(DataFlow::Node sink) { sink instanceof Sink }

  predicate isBarrier(DataFlow::Node barrier) { barrier instanceof Barrier }

  predicate isBarrierIn(DataFlow::Node node) {
    // make sources barriers so that we only report the closest instance
    isSource(node)
  }

  predicate isAdditionalFlowStep(DataFlow::Node node1, DataFlow::Node node2) {
    // flow from `a` to `&a`
    node2.asExpr().(RefExpr).getExpr() = node1.asExpr()
  }

  predicate allowImplicitRead(DataFlow::Node node, DataFlow::ContentSet c) {
    // flow out from tuple content at sinks.
    isSink(node) and
    c.getAReadContent() instanceof DataFlow::TuplePositionContent
  }
}

module CleartextLoggingFlow = TaintTracking::Global<CleartextLoggingConfig>;
