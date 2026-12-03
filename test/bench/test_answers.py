# SPDX-License-Identifier: Apache-2.0
"""Regression cases for the benchmark's cross-engine comparisons."""
import json
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
from bench import answer, same_answer


def rows(values, *, ordered=False, kind="literal"):
    body = {"head": {"vars": ["x"]}, "results": {"bindings": [
        {"x": {"type": kind, "value": v}} for v in values]}}
    return answer("select", json.dumps(body), ordered)[1]


class Answers(unittest.TestCase):
    def test_bindings(self):
        self.assertFalse(same_answer(rows(["900"]), rows(["1000"])))
        self.assertFalse(same_answer(rows(["a", "a", "b"]), rows(["b", "a", "b"])))
        self.assertTrue(same_answer(rows(["a", "b"]), rows(["b", "a"])))
        self.assertFalse(same_answer(rows(["a", "b"], ordered=True), rows(["b", "a"], ordered=True)))

    def test_blank_nodes(self):
        self.assertTrue(same_answer(rows(["a", "a"], kind="bnode"), rows(["b", "b"], kind="bnode")))
        self.assertFalse(same_answer(rows(["a", "a"], kind="bnode"), rows(["a", "b"], kind="bnode")))

    def test_graphs(self):
        def graph(s):
            return answer("graph", s, False)[1]
        self.assertTrue(same_answer(graph('_:a <urn:p> "x" .'),
                                    graph('_:b <urn:p> "x"^^<http://www.w3.org/2001/XMLSchema#string> .')))
        self.assertFalse(same_answer(graph('_:a <urn:p> "x" .'), graph('_:a <urn:p> "y" .')))


if __name__ == "__main__":
    unittest.main()
