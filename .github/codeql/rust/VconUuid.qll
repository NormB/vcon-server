// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
/**
 * The vCon uuids that the repository's rust/cleartext-logging does not
 * follow: those the example clients and the scale harness print, which
 * are the uuids they made. A vCon's uuid in the server's crates is still
 * followed, since the catalogs seal it (scripts/check_style.py's
 * uuid-in-message rule).
 */

import rust
import codeql.rust.dataflow.DataFlow
import codeql.rust.security.SensitiveData

/** The name a sensitive-data source was found by: a variable, a function or a field. */
private string sourceName(SensitiveData source) {
  result = source.asExpr().(VariableAccess).getVariable().getText()
  or
  result = source.asExpr().(InvocationExpr).getResolvedTarget().(Function).getName().getText()
  or
  result = source.asExpr().(FieldExpr).getIdentifier().getText()
}

/**
 * Holds if `name` names a vCon's uuid: `uuid`, `uuids`, or either after a
 * prefix and an underscore (`gzip_uuid`, `new_uuid`, `random_uuid`).
 */
bindingset[name]
predicate isVconUuidName(string name) { name.regexpMatch("(?i)([a-z0-9]+_)*uuids?") }

/**
 * Holds if `place`, a directory or a file from the repository's root, holds
 * code that prints the vCon uuids it makes. The data is in
 * ext/example-places.model.yml.
 */
extensible predicate exampleSourcePlace(string place);

/** Holds if `path`, from the repository's root, is in or is one of the example places. */
bindingset[path]
predicate isExamplePath(string path) {
  exists(string place | exampleSourcePlace(place) |
    path = place or path.matches(place + "/%")
  )
}

/**
 * Holds if `source` is a vCon's uuid in an example client or the scale
 * harness: found by a vCon uuid's name, classed as an account id only.
 */
predicate isExampleVconUuid(DataFlow::Node source) {
  exists(SensitiveData data | data = source |
    isVconUuidName(sourceName(data)) and
    forall(SensitiveDataClassification c | c = data.getClassification() |
      c = SensitiveDataClassification::id()
    ) and
    isExamplePath(source.getLocation().getFile().getRelativePath())
  )
}
