// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
/**
 * The lines the repository's rust/cleartext-logging reports in this
 * directory's files, by path and line: Reported.expected lists
 * each, and each is marked `// reported` in its file.
 */

import rust
import CleartextLoggingQuery

from CleartextLoggingFlow::PathNode source, CleartextLoggingFlow::PathNode sink
where CleartextLoggingFlow::flowPath(source, sink)
select sink.getNode().getLocation().getFile().getRelativePath(),
  sink.getNode().getLocation().getStartLine()
