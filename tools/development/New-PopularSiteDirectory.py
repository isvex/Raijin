# Builds Raijin/native/raijin-shell/src/popular_sites.txt, the offline popular-site directory for address-bar suggestions.
# Source: the Majestic Million (https://majestic.com/reports/majestic-million), Majestic-12 Ltd, licensed CC BY 3.0
# (https://creativecommons.org/licenses/by/3.0/). Download only the top rows (the first ~40,000 lines are enough):
#   stream https://downloads.majestic.com/majestic_million.csv and keep its header plus 40,000 rows, then run
#   python -I New-PopularSiteDirectory.py top40k.csv ../../Raijin/native/raijin-shell/src/popular_sites.txt
# Keeps 20,000 domains in rank order after dropping adult/gambling sites, infrastructure people do not type and
# machine-generated names. Nothing is fetched at run time; the browser only matches typed prefixes against this list.import csv,sys,re
src,out=sys.argv[1],sys.argv[2]
# Whole tokens (split on '.' and '-') that mark adult/gambling sites or infrastructure people do not type.
deny_tokens={'porn','porno','sex','xxx','xvideos','xhamster','xnxx','pornhub','redtube','youporn','nude','nudes','hentai','escort','escorts','milf','fetish','bdsm','onlyfans','chaturbate','stripchat','camsoda','livejasmin','bongacams','brazzers','casino','casinos','poker','betting','bet365','slots','gambling',
 'cdn','cdns','api','apis','static','assets','analytics','ads','adserver','adservice','adsystem','doubleclick','tag','tags','tagmanager','pixel','track','tracker','tracking','metrics','stats','telemetry','beacon','akamai','akamaihd','akamaized','edgekey','edgesuite','cloudfront','amazonaws','googleusercontent','gstatic','googleapis','googlesyndication','googleadservices','googletagmanager','ytimg','fbcdn','twimg','cloudflare','jsdelivr','unpkg','bootstrapcdn','fastly','azureedge','msedge','trafficmanager','criteo','taboola','outbrain','scorecardresearch','quantserve','hotjar','mixpanel','segment','newrelic','sentry','optimizely','adnxs','rubiconproject','pubmatic','openx','casalemedia'}
deny_parts=('porn','xvideo','hentai','sexy','onlyfan')
seen=set();out_rows=[]
with open(src,encoding='utf-8') as f:
    for row in csv.DictReader(f):
        d=row['Domain'].strip().lower()
        if not re.fullmatch(r'[a-z0-9-]+(\.[a-z0-9-]+)+',d) or len(d)>48 or d in seen: continue
        tokens=set(re.split(r'[.-]',d))
        if tokens & deny_tokens or any(p in d for p in deny_parts): continue
        name=d.split('.')[-2]
        if len(re.findall(r'\d',name))>=3 or re.search(r'[bcdfghjklmnpqrstvwxz]{5,}',name) or len(name)>24: continue # Machine-generated names people never type
        seen.add(d);out_rows.append(d)
        if len(out_rows)>=20000: break
with open(out,'w',encoding='ascii',newline='\n') as f:
    f.write('\n'.join(out_rows)+'\n')
print(len(out_rows), out_rows[:12], out_rows[-3:])
