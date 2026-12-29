# SPDX-License-Identifier: Apache-2.0
"""The bench leg's driver (docs/design.md §6), run by test/bench.sh with the
server up and the endpoint on 127.0.0.1:7878:

  1. the dataset made (generate.py) as N-Triples;
  2. loaded into the store by kb.load_file(), one transaction, then VACUUM
     (ANALYZE) -- the index-only scans want the visibility map -- with the
     time, the WAL written, and each relation's size;
  3. loaded into oxigraph's own store by its CLI's bulk loader (RocksDB),
     then compacted with oxigraph optimize before opening it read-only.
     Measure both steps separately and record the final directory size.
  4. each query through oxigraph's server (serve-read-only on
     127.0.0.1:7979), through the store's endpoint, and through SQL
     (kb.sparql_text()): JSON results, or N-Triples for graphs, the same
     client on a kept-alive connection, a warm-up then KB_BENCH_RUNS timed
     runs; the full answers compared outside the timed interval.  And one more row, "connect": ASK {} on a new connection each
     time, which the endpoint serves by a new session (a background worker
     started, connected to the database).

    bench.py WORKDIR PRODUCTS RUNS

Results: WORKDIR/bench/results.json and results.md.
"""
from collections import Counter
import json
import os
import statistics
import subprocess
import sys
import time

import psycopg
import requests
import rdflib
from rdflib.compare import isomorphic

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import generate  # noqa: E402
sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "sparql"))
from run_w3c import results_from_json, solutions_graph  # noqa: E402

# Preserve lexical forms when decoding terms received from each server.
rdflib.NORMALIZE_LITERALS = False

NS = generate.NS
V = generate.V
OXIGRAPH = os.environ.get("KB_OXIGRAPH_CLI", "/engine/oxigraph")
PG_URL = "http://127.0.0.1:7878/postgres/query"
OX_URL = "http://127.0.0.1:7979/query"
AUTH = ("postgres", "x")

PREFIXES = f"""PREFIX v: <{V}>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
PREFIX foaf: <http://xmlns.com/foaf/0.1/>
PREFIX dc: <http://purl.org/dc/elements/1.1/>
PREFIX xsd: <http://www.w3.org/2001/XMLSchema#>
"""


def queries(info):
    p = f"<{NS}product/{info['reviewed_product']}>"
    return [
        ("lookup", "one product's triples",
         f"SELECT ?p ?o WHERE {{ {p} ?p ?o }}"),
        ("star", "products with a feature, a filter, sorted, 10",
         f"""SELECT ?product ?label WHERE {{
  ?product v:productFeature <{NS}feature/17> ; rdfs:label ?label ; v:numeric1 ?n1 .
  FILTER(?n1 > 1000) }} ORDER BY ?label ?product LIMIT 10"""),
        ("reviews", "a product's reviews, their reviewers, a rating",
         f"""SELECT ?title ?name ?r1 WHERE {{
  ?review v:reviewFor {p} ; v:reviewer ?person ; dc:title ?title .
  ?person foaf:name ?name OPTIONAL {{ ?review v:rating1 ?r1 }} }}"""),
        ("offers", "a product's cheapest offers, their vendors' countries",
         f"""SELECT ?offer ?price ?country WHERE {{
  ?offer v:product {p} ; v:vendor ?vendor ; v:price ?price . ?vendor v:country ?country
}} ORDER BY ?price ?offer LIMIT 10"""),
        ("recent", "a product's reviews by date, 5",
         f"""SELECT ?title ?date WHERE {{ ?r v:reviewFor {p} ; dc:title ?title ; v:reviewDate ?date }}
ORDER BY DESC(?date) ?title LIMIT 5"""),
        ("ask", "ASK: a product's feature, by its label",
         f"""ASK {{ {p} v:productFeature ?f . ?f rdfs:label ?l FILTER(STRSTARTS(?l, "feature")) }}"""),
        ("describe", "DESCRIBE a product",
         f"DESCRIBE {p}"),
        ("path", "products of a type and its subtypes (subClassOf*)",
         f"""SELECT (COUNT(?product) AS ?n) WHERE {{ ?t rdfs:subClassOf* <{NS}type/1> . ?product a ?t }}"""),
        ("group-offers", "every offer, by its vendor's country",
         """SELECT ?country (COUNT(?offer) AS ?n) (AVG(?price) AS ?avg) WHERE {
  ?offer v:vendor ?vendor ; v:price ?price . ?vendor v:country ?country
} GROUP BY ?country ORDER BY DESC(?n) ?country"""),
        ("group-reviews", "every review, by its reviewer's country",
         """SELECT ?country (COUNT(?review) AS ?n) WHERE {
  ?review v:reviewer ?person . ?person v:country ?country } GROUP BY ?country ORDER BY ?country"""),
        ("range", "offers of a month under 100, by dateTime and decimal",
         """SELECT (COUNT(?offer) AS ?n) WHERE { ?offer v:validFrom ?from ; v:price ?price
  FILTER(?from >= "2007-01-01T00:00:00"^^xsd:dateTime && ?from < "2007-02-01T00:00:00"^^xsd:dateTime
         && ?price < 100) }"""),
        ("text", "labels that contain a word (every label decoded)",
         """SELECT ?s ?label WHERE { ?s rdfs:label ?label FILTER(CONTAINS(?label, "zebra")) }"""),
        ("count", "COUNT(*) of the default graph",
         "SELECT (COUNT(*) AS ?n) WHERE { ?s ?p ?o }"),
        ("predicates", "DISTINCT predicates (a full scan)",
         "SELECT DISTINCT ?p WHERE { ?s ?p ?o }"),
    ]


def kind(query):
    head = query.lstrip().split(None, 1)[0].upper()
    return "graph" if head in ("DESCRIBE", "CONSTRUCT") else "ask" if head == "ASK" else "select"


def rdf_term(term):
    # A simple literal and an explicitly xsd:string literal are one RDF term.
    if isinstance(term, rdflib.Literal) and term.datatype == rdflib.XSD.string:
        return rdflib.Literal(str(term))
    return term


def answer(kind, body, ordered):
    if kind == "graph":
        graph = rdflib.Graph()
        for s, p, o in rdflib.Graph().parse(data=body, format="nt"):
            graph.add((s, p, rdf_term(o)))
        return len(graph), graph
    result = results_from_json(body)
    if kind == "ask":
        return result[1], result[1]
    _, variables, rows = result
    # Most benchmarks have no blank nodes. Compare their typed bindings
    # directly, reserving graph isomorphism for answers that require renaming.
    if any(isinstance(term, rdflib.BNode) for row in rows for term in row.values()):
        contents = solutions_graph(variables, rows, normalize=rdf_term, ordered=ordered)
    else:
        bindings = [tuple(sorted((name, rdf_term(term)) for name, term in row.items())) for row in rows]
        contents = bindings if ordered else Counter(bindings)
    return len(rows), (variables, contents)


def same_answer(expected, actual):
    if isinstance(expected, tuple) and isinstance(actual, tuple):
        if expected[0] != actual[0]:
            return False
        expected, actual = expected[1], actual[1]
    if isinstance(expected, rdflib.Graph):
        return isinstance(actual, rdflib.Graph) and isomorphic(expected, actual)
    return expected == actual


def watdiv_queries():
    # Concrete instances of L1, L4 and S3 in the WatDiv Basic Testing set.
    ws = "http://db.uwaterloo.ca/~galuc/wsdbm/"
    schema = "http://schema.org/"
    og = "http://ogp.me/ns#"
    for i in (0, 1):
        yield f"L1-{i}", "subscriptions and liked products", f"""SELECT ?u ?p ?caption WHERE {{
            ?u <{ws}subscribes> <{ws}Website{i}> ; <{ws}likes> ?p . ?p <{schema}caption> ?caption }}"""
        yield f"L4-{i}", "products with a topic and caption", f"""SELECT ?p ?caption WHERE {{
            ?p <{og}tag> <{ws}Topic{i}> ; <{schema}caption> ?caption }}"""
        # Category 4 has books with all three properties in the published
        # 10M dataset; category 0 exercises an empty intersection.
        category = (0, 4)[i]
        yield f"S3-{category}", "product category, genre and publisher", f"""SELECT ?p ?caption ?genre ?publisher WHERE {{
            ?p a <{ws}ProductCategory{category}> ; <{schema}caption> ?caption ;
               <{ws}hasGenre> ?genre ; <{schema}publisher> ?publisher }}"""


def http(client, url, query, k):
    accept = "application/n-triples" if k == "graph" else "application/sparql-results+json"
    start = time.perf_counter()
    r = client.post(url, data=PREFIXES + query, auth=AUTH,
                    headers={"Content-Type": "application/sparql-query", "Accept": accept}, timeout=3600)
    body = r.text
    elapsed = time.perf_counter() - start
    if r.status_code != 200:
        raise RuntimeError(f"{url}: {r.status_code} {body[:300]}")
    return elapsed, body


def sql(conn, query, k):
    fmt = "ntriples" if k == "graph" else "json"
    start = time.perf_counter()
    body = conn.execute("SELECT kb.sparql_text(%s, %s)", (PREFIXES + query, fmt)).fetchone()[0]
    return time.perf_counter() - start, body


def sql_connecting(query, k):
    start = time.perf_counter()
    with psycopg.connect(host="/tmp", dbname="postgres", user="postgres", autocommit=True) as conn:
        _, body = sql(conn, query, k)
    return time.perf_counter() - start, body


def store_sizes(conn):
    """The store's quads, terms and bytes, and each of its relations' bytes."""
    rels = conn.execute("""
        SELECT c.relname, pg_relation_size(c.oid) AS bytes
        FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'kb' AND c.relkind IN ('r', 'i') ORDER BY c.relkind DESC, c.relname""").fetchall()
    total = conn.execute("""
        SELECT sum(pg_total_relation_size(c.oid)) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'kb' AND c.relkind = 'r'""").fetchone()[0]
    quads, terms = conn.execute("SELECT (SELECT count(*) FROM kb.quads), (SELECT count(*) FROM kb.terms)").fetchone()
    return {"quads": quads, "terms": terms, "bytes": int(total), "relations": {name: int(b) for name, b in rels}}


def du(path):
    total = sst = 0
    for root, _, files in os.walk(path):
        for f in files:
            n = os.path.getsize(os.path.join(root, f))
            total += n
            if f.endswith(".sst"):
                sst += n
    return total, sst


def wait_for(url, seconds=60):
    deadline = time.time() + seconds
    while time.time() < deadline:
        try:
            requests.get(url, timeout=1)
            return
        except requests.RequestException:
            time.sleep(0.2)
    raise RuntimeError(f"{url} did not answer")


def main():
    work, products, runs = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    bench = os.path.join(work, "bench")
    os.makedirs(bench, exist_ok=True)
    data = os.path.join(bench, "data.nt")
    results = {"products": products, "runs": runs, "cpus": os.cpu_count()}

    t = time.perf_counter()
    if os.environ.get("KB_WATDIV"):
        data = "/watdiv/data.nt"
        with open(data, "rb") as triples:
            info = {"triples": sum(1 for line in triples if line.strip() and not line.lstrip().startswith(b"#"))}
        workload = watdiv_queries()
        results["workload"] = "WatDiv"
    else:
        info = generate.generate(products, data)
        workload = queries(info)
        results["workload"] = f"{products:,} products"
    results["dataset"] = info
    results["dataset"]["bytes"] = os.path.getsize(data)
    print(f"dataset: {info['triples']} triples, {os.path.getsize(data) >> 20} MB of N-Triples "
          f"({time.perf_counter() - t:.1f} s to make)", flush=True)

    # the store
    conn = psycopg.connect(host="/tmp", dbname="postgres", user="postgres", autocommit=True)
    conn.execute("CREATE EXTENSION IF NOT EXISTS pg_knowledge_base")
    lsn0 = conn.execute("SELECT pg_current_wal_lsn()").fetchone()[0]
    t = time.perf_counter()
    loaded = conn.execute("SELECT kb.load_file(%s, 'ntriples')", (data,)).fetchone()[0]
    load_s = time.perf_counter() - t
    wal = conn.execute("SELECT pg_wal_lsn_diff(pg_current_wal_lsn(), %s)", (lsn0,)).fetchone()[0]
    t = time.perf_counter()
    conn.execute("VACUUM (ANALYZE) kb.quads")
    conn.execute("VACUUM (ANALYZE) kb.terms")
    vacuum_s = time.perf_counter() - t
    results["store"] = {"loaded": loaded, "load_s": load_s, "vacuum_s": vacuum_s, "wal_bytes": int(wal),
                        **store_sizes(conn)}
    st = results["store"]
    print(f"store: {loaded} quads loaded in {load_s:.1f} s ({loaded / load_s:,.0f} q/s), VACUUM {vacuum_s:.1f} s, "
          f"{int(wal) >> 20} MB of WAL, {st['bytes'] >> 20} MB ({st['bytes'] / st['quads']:.0f} B/quad), "
          f"{st['terms']} terms", flush=True)

    # the same document by a bulk load, in a database of its own, dropped
    # before the queries so that its pages leave shared buffers
    conn.execute("DROP DATABASE IF EXISTS kb_bulk")
    conn.execute("CREATE DATABASE kb_bulk")
    with psycopg.connect(host="/tmp", dbname="kb_bulk", user="postgres", autocommit=True) as bconn:
        bconn.execute("CREATE EXTENSION pg_knowledge_base")
        lsn0 = bconn.execute("SELECT pg_current_wal_lsn()").fetchone()[0]
        t = time.perf_counter()
        bconn.execute("SELECT kb.load_file(%s, 'ntriples', bulk => true)", (data,))
        bulk_s = time.perf_counter() - t
        bulk_wal = bconn.execute("SELECT pg_wal_lsn_diff(pg_current_wal_lsn(), %s)", (lsn0,)).fetchone()[0]
        t = time.perf_counter()
        bconn.execute("VACUUM (ANALYZE) kb.quads")
        bconn.execute("VACUUM (ANALYZE) kb.terms")
        bulk_vacuum_s = time.perf_counter() - t
        results["store_bulk"] = {"load_s": bulk_s, "vacuum_s": bulk_vacuum_s, "wal_bytes": int(bulk_wal),
                                 **store_sizes(bconn)}
    conn.execute("DROP DATABASE kb_bulk")
    sb = results["store_bulk"]
    print(f"store, bulk: {sb['quads']} quads loaded in {bulk_s:.1f} s ({sb['quads'] / bulk_s:,.0f} q/s), "
          f"VACUUM {bulk_vacuum_s:.1f} s, {sb['wal_bytes'] >> 20} MB of WAL, {sb['bytes'] >> 20} MB "
          f"({sb['bytes'] / sb['quads']:.0f} B/quad){'' if sb['quads'] == st['quads'] else '  QUADS DIFFER'}",
          flush=True)

    # oxigraph's store
    ox_dir = os.path.join(bench, "oxigraph")
    subprocess.run(["rm", "-rf", ox_dir], check=True)
    t = time.perf_counter()
    subprocess.run([OXIGRAPH, "load", "--location", ox_dir, "--file", data], check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ox_load_s = time.perf_counter() - t
    # Bulk loading already collects statistics. Time compaction separately.
    t = time.perf_counter()
    subprocess.run([OXIGRAPH, "optimize", "--location", ox_dir], check=True)
    ox_optimize_s = time.perf_counter() - t
    ox_total, ox_sst = du(ox_dir)
    results["oxigraph"] = {"load_s": ox_load_s, "optimize_s": ox_optimize_s,
                           "bytes": ox_total, "sst_bytes": ox_sst}
    print(f"oxigraph: loaded in {ox_load_s:.1f} s ({info['triples'] / ox_load_s:,.0f} t/s, bulk loader), "
          f"optimize {ox_optimize_s:.1f} s, {ox_total >> 20} MB ({ox_total / info['triples']:.0f} B/triple)", flush=True)

    server = subprocess.Popen([OXIGRAPH, "serve-read-only", "--location", ox_dir, "--bind", "127.0.0.1:7979"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        wait_for("http://127.0.0.1:7979/")
        wait_for("http://127.0.0.1:7878/postgres/")
        results["queries"] = []
        ox, pg = requests.Session(), requests.Session()
        cases = [(name, what, query, False) for name, what, query in workload]
        cases.append(("connect", "ASK {} on a new connection", "ASK {}", True))
        for name, what, query, fresh in cases:
            k = kind(query)
            row = {"name": name, "what": what, "query": query}
            reference = None
            row["agree"] = True
            for path, fn in (("oxigraph", lambda: http(requests if fresh else ox, OX_URL, query, k)),
                             ("pg_http", lambda: http(requests if fresh else pg, PG_URL, query, k)),
                             ("pg_sql", lambda: sql_connecting(query, k) if fresh else sql(conn, query, k))):
                times = []
                for run in range(runs + 1):
                    elapsed, body = fn()
                    size, contents = answer(k, body, "ORDER BY" in query)
                    if reference is None:
                        reference = contents
                    elif not same_answer(reference, contents):
                        row["agree"] = False
                        print(f"{name}: {path} run {run} differs from Oxigraph", flush=True)
                    if run:
                        times.append(elapsed)
                row[path] = {"median_ms": statistics.median(times) * 1000, "min_ms": min(times) * 1000,
                             "answer": size}
            results["queries"].append(row)
            print(f"{name:14} oxigraph {row['oxigraph']['median_ms']:9.2f} ms   endpoint {row['pg_http']['median_ms']:9.2f} ms"
                  f"   sql {row['pg_sql']['median_ms']:9.2f} ms   answer {row['oxigraph']['answer']}"
                  f"{'' if row['agree'] else '  DIFFERS: ' + str((row['pg_http']['answer'], row['pg_sql']['answer']))}",
                  flush=True)
    finally:
        server.terminate()
        server.wait()

    with open(os.path.join(bench, "results.json"), "w") as f:
        json.dump(results, f, indent=2)
    with open(os.path.join(bench, "results.md"), "w") as f:
        f.write(report(results))
    print(report(results))
    agree = all(q["agree"] for q in results["queries"])
    return 0 if agree and results["store_bulk"]["quads"] == results["store"]["quads"] else 1


def report(r):
    d, s, o, b = r["dataset"], r["store"], r["oxigraph"], r["store_bulk"]
    mb = lambda b: f"{b / (1 << 20):,.0f} MB"  # noqa: E731
    lines = [
        f"# Bench: {d['triples']:,} triples ({r['workload']}), {r['cpus']} CPUs",
        "",
        "| | pg_knowledge_base | oxigraph (RocksDB) |",
        "|---|---:|---:|",
        f"| load | {s['load_s']:.1f} s ({s['loaded'] / s['load_s']:,.0f} quads/s), one transaction"
        f" | {o['load_s']:.1f} s ({d['triples'] / o['load_s']:,.0f} triples/s), bulk loader |",
        f"| after the load | VACUUM (ANALYZE) {s['vacuum_s']:.1f} s | oxigraph optimize {o['optimize_s']:.1f} s |",
        f"| on disk | {mb(s['bytes'])} ({s['bytes'] / s['quads']:.0f} B/quad) + {mb(s['wal_bytes'])} of WAL"
        f" | {mb(o['bytes'])} ({o['bytes'] / d['triples']:.0f} B/triple) |",
        f"| bulk load (`bulk => true`) | {b['load_s']:.1f} s ({b['quads'] / b['load_s']:,.0f} quads/s), then VACUUM"
        f" (ANALYZE) {b['vacuum_s']:.1f} s | -- |",
        f"| on disk after it | {mb(b['bytes'])} ({b['bytes'] / b['quads']:.0f} B/quad) + {mb(b['wal_bytes'])} of WAL"
        f" | -- |",
        "",
        "The store's relations:",
        "",
        "| relation | size | B/quad | B/quad, bulk-loaded |",
        "|---|---:|---:|---:|",
    ]
    for name, size in s["relations"].items():
        if size:
            bulk_size = b["relations"].get(name, 0)
            lines.append(f"| kb.{name} | {mb(size)} | {size / s['quads']:.1f} | {bulk_size / b['quads']:.1f} |")
    lines += [
        "",
        f"Queries: the median of {r['runs']} runs after a warm-up, in ms, on a kept-alive connection but for"
        " \"connect\"; the answer is the rows, the triples or the boolean.",
        "",
        "| query | | oxigraph | endpoint | SQL | answer |",
        "|---|---|---:|---:|---:|---:|",
    ]
    for q in r["queries"]:
        lines.append(f"| {q['name']} | {q['what']} | {q['oxigraph']['median_ms']:.2f} | {q['pg_http']['median_ms']:.2f}"
                     f" | {q['pg_sql']['median_ms']:.2f} | {q['oxigraph']['answer']}"
                     f"{'' if q['agree'] else ' (differs)'} |")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    sys.exit(main())
