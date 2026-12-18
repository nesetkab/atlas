import json
import re
import sys

src = sys.argv[1] if len(sys.argv) > 1 else '/tmp/atlas-content-agent/'
out = sys.argv[2] if len(sys.argv) > 2 else 'src/blocker.json'

rank = {}
for line in open(src + 'top-1m.csv'):
    r, d = line.strip().split(',')
    rank[d] = int(r)


def registrable(host):
    parts = host.split('.')
    if len(parts) > 2 and len(parts[-1]) == 2 and parts[-2] in ('co', 'com', 'net', 'org', 'ac', 'gov', 'ne', 'or'):
        return '.'.join(parts[-3:])
    return '.'.join(parts[-2:])


def popular(host, limit):
    return rank.get(host, 10**9) <= limit


def esc(s):
    return re.sub(r'([.+?$(){}\[\]\\|])', r'\\\1', s)


def host_filter(host):
    return '^[^:]+://+([^:/]+\\.)?' + esc(host) + '[:/]'


def path_filter(pattern):
    pattern = pattern.rstrip('|')
    if pattern.endswith('^'):
        pattern = pattern[:-1]
    body = esc(pattern).replace('*', '.*').replace('^', '[/:?&=]')
    if not any(c in pattern for c in '/^*'):
        body += '[:/]'
    return '^[^:]+://+([^:/]+\\.)?' + body


domain_rule = re.compile(r'^\|\|([a-z0-9.-]+)\^(\$third-party)?$')
lines = []
for f in ['easylist.txt', 'easyprivacy.txt']:
    lines += [l.strip() for l in open(src + f, encoding='utf-8')]

domains = set()
for l in lines:
    m = domain_rule.match(l)
    if not m:
        continue
    d = m.group(1)
    if popular(d, 1_000_000) or (d != registrable(d) and popular(registrable(d), 2_000)):
        domains.add(d)

extra_domains = [
    'doubleclick.net', 'googlesyndication.com', 'googleadservices.com', 'google-analytics.com',
    'googletagservices.com', 'adservice.google.com', 'amazon-adsystem.com', 'adnxs.com', 'criteo.com',
    'criteo.net', 'taboola.com', 'outbrain.com', 'scorecardresearch.com', 'quantserve.com', 'hotjar.com',
    'moatads.com', 'rubiconproject.com', 'pubmatic.com', 'openx.net', 'casalemedia.com', 'adsrvr.org',
    'bat.bing.com', 'clarity.ms', 'chartbeat.com', 'chartbeat.net', 'mixpanel.com', 'segment.io',
    'branch.io', 'adform.net', 'smartadserver.com', 'teads.tv', 'sharethrough.com', 'indexww.com',
    'yieldmo.com', '3lift.com', 'lijit.com', 'media.net', 'zemanta.com', 'connatix.com', 'ads-twitter.com',
    'static.ads-twitter.com', 'analytics.twitter.com', 'px.ads.linkedin.com', 'snap.licdn.com',
    'ads.linkedin.com', 'alb.reddit.com', 'pixel.wp.com', 'stats.wp.com', 'cdn.krxd.net', 'krxd.net',
    'bluekai.com', 'demdex.net', 'omtrdc.net', 'everesttech.net', 'newrelic.com', 'nr-data.net',
    'sentry-cdn.com', 'adsafeprotected.com', 'doubleverify.com', 'imasdk.googleapis.com',
]
domains.update(extra_domains)
domains.discard('newrelic.com')

paths = [
    'facebook.com/tr/', 'facebook.com/tr?', 'connect.facebook.net/*/fbevents.js',
    'connect.facebook.net/signals/', 'google.com/pagead/', 'google.com/adsense/', 'youtube.com/api/stats/ads',
    'youtube.com/pagead/', 'youtube.com/ptracking', 'twitter.com/i/adsct', 't.co/i/adsct', 'linkedin.com/px/',
    'reddit.com/rp.gif', 'tiktok.com/i18n/pixel/', 'analytics.tiktok.com', 'pinterest.com/ct.html',
    'ct.pinterest.com', 'googletagmanager.com/gtag/js', 'googletagmanager.com/gtm.js',
]

rules = []
for d in sorted(domains):
    rules.append({'trigger': {'url-filter': host_filter(d), 'load-type': ['third-party']}, 'action': {'type': 'block'}})
for p in paths:
    rules.append({'trigger': {'url-filter': path_filter(p), 'load-type': ['third-party']}, 'action': {'type': 'block'}})

path_rule = re.compile(r'^\|\|([a-z0-9.-]+)(/[^$|]*\^?)\|?(\$third-party)?$')
for l in lines:
    m = path_rule.match(l)
    if not m or not popular(registrable(m.group(1)), 10_000) or m.group(1) in domains:
        continue
    trigger = {'url-filter': path_filter(m.group(1) + m.group(2))}
    if m.group(3):
        trigger['load-type'] = ['third-party']
    rules.append({'trigger': trigger, 'action': {'type': 'block'}})

generic = [
    'ins.adsbygoogle', '.adsbygoogle', '[id^="google_ads_iframe"]', '[id^="div-gpt-ad"]', '[id^="dfp-ad-"]',
    '[data-google-query-id]', 'div[data-ad-slot]', 'div[data-ad-unit]', 'div[data-adunit]', '[data-ad-placeholder]',
    '.ad-slot', '.ad-unit', '.ad-banner', '.ad-container', '.ad-wrapper', '.ad-leaderboard', '.ad-sidebar',
    '.ad-placeholder', '.ad_slot', '.ad_unit', '.ad_banner', '.ad_container', '.ad_wrapper', '.adslot',
    '.adunit', '.adbanner', '.adBanner', '.adContainer', '.adWrapper', '.advertisement', '.advertising',
    '.adsbox', '.ad-box', '.ad-block', '.gpt-ad', '.dfp-ad', '.dfp-slot', '.leaderboard-ad', '.sidebar-ad',
    '.top-ad', '.bottom-ad', '.sticky-ad', '.native-ad', '.sponsored-ad', '.trc_rbox_container',
    '.trc_related_container', '[id^="taboola-"]', '.OUTBRAIN', '[data-widget-id^="AR_"]', '.ob-widget',
    '#taboola-below-article-thumbnails', '.taboola', '#ad-leaderboard', '#ad-banner', '#ad_banner', '#adbanner',
    '#ad-container', '#ad_container', '#ad-slot', '#ad-top', '#ad-header', '#ad-footer', '#ad-sidebar',
    '#leaderboard-ad', '#sidebar-ad', '#top-ad', '#bottom-ad', '#google_ads_frame1', 'iframe[src*="doubleclick.net"]',
    'iframe[src*="googlesyndication.com"]', 'iframe[id^="google_ads_"]', 'a[href*="doubleclick.net/"]',
    'a[href^="https://ad.doubleclick.net/"]', 'div[aria-label="Advertisement"]', 'div[aria-label="advertisement"]',
    'aside[aria-label="Advertisement"]', '[class^="AdSlot"]', '[class*="ad-slot "]', '.amp-ad', 'amp-ad',
    'amp-embed[type="taboola"]', '.connatix-container', '.cnx-player-wrapper', '#mys-wrapper', '.mys-wrapper',
]


def safe(sel):
    return ':' not in sel and '#@#' not in sel and len(sel) < 200 and re.fullmatch(r'[A-Za-z0-9_#.\-\[\]="^*$ >~+,\'/]+', sel)


rules.append({'trigger': {'url-filter': '.*'}, 'action': {'type': 'css-display-none', 'selector': ', '.join(generic)}})

site_hide = {}
hide_rule = re.compile(r'^([a-z0-9.,-]+)##(.+)$')
for l in lines:
    m = hide_rule.match(l)
    if not m:
        continue
    sites, sel = m.group(1).split(','), m.group(2)
    if not safe(sel):
        continue
    for s in sites:
        if popular(registrable(s), 3000):
            site_hide.setdefault(s, []).append(sel)
for site in sorted(site_hide):
    sels = sorted(set(site_hide[site]))
    rules.append({'trigger': {'url-filter': '.*', 'if-domain': ['*' + site]}, 'action': {'type': 'css-display-none', 'selector': ', '.join(sels)}})


def covered(host):
    parts = host.split('.')
    return any('.'.join(parts[i:]) in domains for i in range(len(parts) - 1))


allow_rule = re.compile(r'^@@\|\|([a-z0-9.-]+)([^$]*)(\$.*)?$')
for l in lines:
    m = allow_rule.match(l)
    if not m:
        continue
    host, rest, opts = m.group(1), m.group(2), (m.group(3) or '')[1:]
    if not covered(host) or 'badfilter' in opts or 'redirect' in opts:
        continue
    if any(o in opts for o in ('generichide', 'elemhide', 'document', 'popup')):
        continue
    if '|' in rest.rstrip('|') or '$' in rest:
        continue
    trigger = {'url-filter': path_filter(host + rest)}
    for o in opts.split(','):
        if o.startswith('domain='):
            ds = [d for d in o[7:].split('|') if d and not d.startswith('~')]
            if ds:
                trigger['if-domain'] = ['*' + d for d in ds]
    rules.append({'trigger': trigger, 'action': {'type': 'ignore-previous-rules'}})

with open(out, 'w') as fh:
    fh.write('[\n' + ',\n'.join(json.dumps(r, separators=(',', ':')) for r in rules) + '\n]\n')
print(len(rules), 'rules,', len(domains), 'domains,', len(site_hide), 'sites')
