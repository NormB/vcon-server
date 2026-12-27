#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# SPDX-FileCopyrightText: The vcon-server contributors
# Builds the website from website/ and checks what would be published:
# the home page names the project and links to the repository, the custom
# domain is vcon-server.com, every problem type has its built page, the
# search, 404 and llms.txt files exist, the icons the pages name are built
# and every SVG is a plain drawing, and no page carries an inline
# script, an inline style or an event-handler attribute (the pages'
# content-security policy refuses them, so they would not run anyway).
# Then `zola check` fails on any broken internal link, and
# check_site_links.py on any internal link or anchor in the built pages that
# does not resolve, or a problem type without its page. The Pages workflow
# runs this before it publishes; run it by hand after changing the site.
# That the problem pages and the configuration page match the code is
# checked by the test suite (api::site_pages, config::tests::site_page).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT

fail() {
  echo "check-site: $*" >&2
  exit 1
}

[ -d "$root/website" ] || fail "no website/ directory"
# The files the site publishes that are tracked elsewhere, copied into
# website/static (ignored by git).
python3 -I "$root/scripts/stage_site.py" "$root/website"
zola --root "$root/website" build --output-dir "$out/public" >/dev/null
site="$out/public"
version="$(sed -n 's/^version = "\([^"]*\)"$/\1/p' "$root/Cargo.toml" | sed -n 1p)"
[ -n "$version" ] || fail "Cargo.toml has no version"
# The site publishes the description the server serves, byte for byte.
cmp -s "$site/openapi.json" "$root/crates/vcon-server/openapi.json" \
  || fail "the built openapi.json is not crates/vcon-server/openapi.json"

home="$site/index.html"
[ -s "$home" ] || fail "the build has no home page"
grep -qF '<title>vcon-server' "$home" || fail "the home page title does not name vcon-server"
# The title's tagline is the headline, first letter lowered.
headline="$(grep -oP '(?<=<h1>)[^<]+(?=</h1>)' "$home" | sed -n 1p)"
[ -n "$headline" ] || fail "the home page has no headline"
grep -qF "<title>vcon-server — ${headline,}</title>" "$home" || fail "the home page title is not its headline"
grep -qF 'https://github.com/NormB/vcon-server' "$home" || fail "the home page does not link to the repository"
# The note under the lead: this project is not the vCon Conserver, with the
# link to the Conserver, rendered as a link (readme_sync holds its words).
# Zola writes rel="external" on a markdown link to another site.
grep -qP '<p class="notice">This vcon-server, [^<]*<a [^>]*href="https://github\.com/vcon-dev/vcon-server"[^>]*>' "$home" \
  || fail "the home page has no note under the lead linking to the vCon Conserver"
# The note above the hero: recording and keeping conversations is regulated,
# and whoever runs the server answers for it. It is a note of its own, named
# by its heading, and links the page that lists the rules, which is built
# (crates/vcon-server/tests/recording_law_docs.rs holds its words).
grep -qF '<aside class="legal-notice" role="note" aria-labelledby="legal-notice-title">' "$home" \
  || fail "the home page has no note on recording law"
grep -qP '<h2 id="legal-notice-title">[^<]+</h2>' "$home" || fail "the home page's note on recording law has no heading"
grep -qP '<p>Recording conversations, [^<]*<a href="https://vcon-server\.com/docs/recording-law/">[^<]+</a>[^<]*It is not legal advice\.</p>' "$home" \
  || fail "the home page's note on recording law does not link its page"
note_line="$(grep -n -m 1 -F '<aside class="legal-notice"' "$home" | cut -d: -f1)"
hero_line="$(grep -n -m 1 -F '<section class="hero">' "$home" | cut -d: -f1)"
[ -n "$hero_line" ] && [ "$note_line" -lt "$hero_line" ] || fail "the home page's note on recording law is not above the hero"
[ -s "$site/docs/recording-law/index.html" ] || fail "the build has no page on recording law"
# The callout under the title of each page that tells a reader to store,
# copy or move conversations: a page that sets `recording_law = true` in its
# front matter shows it (recording_law_docs.rs holds which pages those are).
callouts=0
for src in "$root"/website/content/docs/*.md; do
  grep -qx 'recording_law = true' "$src" || continue
  name="$(basename "$src" .md)"
  grep -qF '<aside class="legal-callout" role="note"' "$site/docs/$name/index.html" \
    || fail "docs/$name does not show the callout on recording law"
  callouts=$((callouts + 1))
done
[ "$callouts" -gt 0 ] || fail "no page shows the callout on recording law"
[ "$(cat "$site/CNAME" 2>/dev/null)" = "vcon-server.com" ] || fail "CNAME is not vcon-server.com"
grep -qF 'https://www.linkedin.com/in/nbrandinger' "$home" || fail "the home page lacks the author's credit"
grep -qF 'https://github.com/sponsors/NormB' "$home" || fail "the home page lacks the sponsor link"

for f in 404.html llms.txt robots.txt openapi.json search_index.en.js elasticlunr.min.js js/search.js; do
  [ -s "$site/$f" ] || fail "the build has no $f"
done

# The icons each page names are built, and every SVG on the site or in the
# brand files is a plain drawing: no script, style, link or embedded object.
for f in favicon.svg favicon.ico apple-touch-icon.png og-image.png; do
  [ -s "$site/$f" ] || fail "the build has no $f"
done
grep -qF 'rel="icon" href="https://vcon-server.com/favicon.ico" sizes="32x32"' "$home" || fail "the home page does not name favicon.ico"
grep -qF 'rel="icon" href="https://vcon-server.com/favicon.svg" type="image/svg+xml"' "$home" || fail "the home page does not name favicon.svg"
grep -qF 'rel="apple-touch-icon" href="https://vcon-server.com/apple-touch-icon.png"' "$home" || fail "the home page does not name the touch icon"
grep -qF 'property="og:image" content="https://vcon-server.com/og-image.png"' "$home" || fail "the home page does not name its preview image"
for svg in "$site"/*.svg "$root"/assets/brand/*.svg; do
  if grep -Pqi '<script|<style|<foreignObject|href\s*=|url\(' "$svg"; then
    rel="${svg#"$site"/}"
    fail "${rel#"$root"/} is not a plain drawing"
  fi
done

# The retired contributor agreement stays published (decision iv), marked
# retired. That website/content/cla.md reproduces CLA.md byte for byte, with
# its notice, is held by crates/vcon-server/tests/governance_docs/agreement.rs,
# which the commit hook runs; here the built page must exist and show it.
cla_built="$site/cla/index.html"
[ -s "$cla_built" ] || fail "the build has no CLA page"
grep -qF '<strong>Retired on ' "$cla_built" || fail "the built CLA page does not show that the agreement is retired"
grep -qF '>Retired contributor agreement</a>' "$home" || fail "the home page's footer does not link the retired agreement"
grep -qF '/blob/main/AI_POLICY.md">AI policy</a>' "$home" || fail "the home page's footer does not link the AI policy"

# Search works only if the page loads js/search.js and names the two files
# that script fetches when the search box is first used, and loads neither
# of those itself: the index is the site's largest file.
grep -qP '<script src="[^"]*js/search\.js[^"]*" defer>' "$home" || fail "the home page does not load js/search.js"
for script in elasticlunr.min.js search_index.en.js; do
  grep -qP "data-(lunr|index)=\"[^\"]*${script//./\\.}" "$home" || fail "the home page's search box does not name $script"
  if grep -qP "<script[^>]*${script//./\\.}" "$home"; then fail "the home page loads $script before the search box is used"; fi
done

pages=0
for src in "$root"/website/content/problems/*.md; do
  name="$(basename "$src" .md)"
  [ "$name" = "_index" ] && continue
  built="$site/problems/$name/index.html"
  [ -s "$built" ] || fail "problem type $name has no built page"
  grep -qF "https://vcon-server.com/problems/$name" "$built" || fail "the $name page does not show its type"
  pages=$((pages + 1))
done
[ "$pages" -gt 0 ] || fail "no problem pages"

# Every <script> must load a file; no <style> element, style attribute or
# on...= handler anywhere. And the description a link preview shows
# (og:description) is the page's own description, not the site's on every
# page.
while IFS= read -r -d '' html; do
  rel="${html#"$site"/}"
  described="$(grep -oP '(?<=<meta name="description" content=")[^"]*' "$html" | sed -n 1p)"
  previewed="$(grep -oP '(?<=<meta property="og:description" content=")[^"]*' "$html" | sed -n 1p)"
  [ -n "$described" ] || fail "$rel has no description"
  [ "$described" = "$previewed" ] || fail "$rel: og:description is not the page's description"
  if grep -Pq '<script(?![^>]*\ssrc=)[^>]*>' "$html"; then fail "$rel has an inline script"; fi
  if grep -Pqi '<style[\s>]' "$html"; then fail "$rel has a <style> element"; fi
  if grep -Pqi '<[a-z][^>]*\sstyle\s*=' "$html"; then fail "$rel has a style attribute"; fi
  if grep -Pqi '<[a-z][^>]*\son[a-z]+\s*=' "$html"; then fail "$rel has an event-handler attribute"; fi
  # Every email address is between Cloudflare's email_off markers, which
  # base.html puts around the page's content: outside them the zone's email
  # obfuscation rewrites it, in a code block too, into "[email protected]"
  # for every reader without JavaScript.
  if grep -Pq '[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}' \
    <<<"$(perl -0pe 's/<!--email_off-->.*?<!--\/email_off-->//gs' "$html")"; then
    fail "$rel has an email address outside <!--email_off-->"
  fi
  # Every page: the strip on recording law, first under the header, and the
  # page it links in the top navigation.
  grep -qF '<p class="legal-strip" role="note" aria-label="Recording law">' "$html" \
    || fail "$rel has no strip on recording law"
  grep -qF 'href="https://vcon-server.com/docs/recording-law/">Recording law by jurisdiction</a>' "$html" \
    || fail "$rel's strip does not link the page on recording law"
  grep -qF 'href="https://vcon-server.com/docs/recording-law/">Recording law</a>' "$html" \
    || fail "$rel's top navigation does not link the page on recording law"
  grep -qF "href=\"https://github.com/NormB/vcon-server/releases/tag/v$version\">v$version</a>" "$html" \
    || fail "$rel's footer does not name v$version, the version of Cargo.toml, with a link to its release notes"
done < <(find "$site" -name '*.html' -print0)

# The home page's numbers come only from website/data/metrics.toml, which
# pages.yml writes from CI's runs of the commit it deploys
# (scripts/published_metrics.py) and nothing commits. The page states exactly
# what that file says, or no number when it is absent. Then the same site,
# built with a made-up file, must state the made-up numbers: a number typed
# into the template, or a template that stopped reading the file, fails.
# The metrics element is a list of tiles over several lines: its opening tag
# (which carries the data- attributes) then its text, tags removed and
# whitespace collapsed, on one line.
metrics_line() {
  perl -0777 -ne 'if (/(<ul class="metrics"[^>]*>)(.*?)<\/ul>/s) {
    my ($tag, $text) = ($1, $2); $text =~ s/<[^>]+>//g; $text =~ s/\s+/ /g; print "$tag$text\n" }' "$1"
}
metrics_check() { # built page, data file
  local page=$1 data=$2 line tests coverage
  line="$(metrics_line "$page")"
  if [ ! -f "$data" ]; then
    [ -z "$line" ] || fail "the home page states numbers with no data file: $line"
    return
  fi
  tests="$(sed -n 's/^automated_tests = \([0-9][0-9]*\)$/\1/p' "$data")"
  coverage="$(sed -n 's/^line_coverage = "\([0-9.]*\)"$/\1/p' "$data")"
  [ -n "$tests" ] && [ -n "$coverage" ] || fail "$data does not hold automated_tests and line_coverage"
  grep -qF "data-tests=\"$tests\"" <<<"$line" && grep -qF "$tests automated tests" <<<"$line" \
    || fail "the home page does not state the $tests automated tests $data holds: ${line:-no metrics line}"
  grep -qF "data-coverage=\"$coverage\"" <<<"$line" && grep -qF "$coverage% of lines" <<<"$line" \
    || fail "the home page does not state the $coverage% coverage $data holds: ${line:-no metrics line}"
}
metrics_check "$home" "$root/website/data/metrics.toml"
# Two made-up files with different numbers: a number typed into the template
# could match one of them, never both.
fixture="$out/fixture"
cp -r "$root/website" "$fixture"
mkdir -p "$fixture/data"
for made_up in '4321 765 987 77.5 0123456' '1234 81 90 90.0 89abcde'; do
  read -r tests covered counted coverage commit <<<"$made_up"
  printf '%s\n' "automated_tests = $tests" "lines_covered = $covered" "lines_counted = $counted" \
    "line_coverage = \"$coverage\"" "commit = \"${commit}89abcdef0123456789abcdef012345678\"" \
    'run = "https://github.com/NormB/vcon-server/actions/runs/1"' > "$fixture/data/metrics.toml"
  zola --root "$fixture" build --output-dir "$out/fixture-public" --force >/dev/null
  metrics_check "$out/fixture-public/index.html" "$fixture/data/metrics.toml"
  grep -qF "$covered of $counted lines" "$out/fixture-public/index.html" || fail "the home page does not state the lines counted"
  grep -qF "<code>$commit</code>" "$out/fixture-public/index.html" || fail "the home page does not name the commit measured"
done

zola --root "$root/website" check >/dev/null || fail "zola check found a broken link"
# Every internal link and anchor in the built pages, and the problem types
# in openapi.json against the built problem pages; nothing is fetched.
python3 -I "$root/scripts/check_site_links.py" "$site" "https://vcon-server.com" \
  || fail "the built site has a broken internal link or problem type (listed above)"
# The built site serves /.well-known/security.txt (RFC 9116), valid, naming
# this site and the private report route, and not within 30 days of its
# Expires; and no other hidden path, since pages.yml uploads hidden paths.
python3 -I "$root/scripts/check_security_txt.py" --site "$site" >/dev/null \
  || fail "the built site's security.txt fails (listed above)"
echo "check-site: ok ($pages problem pages)"
