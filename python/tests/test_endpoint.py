from __future__ import annotations

import json
import unittest

from routerplus import (
    EndpointFetchResponse,
    ModelConfigError,
    call_endpoint,
    resolve_connection_from_config,
)

CONNECTION = resolve_connection_from_config(
    {"provider": "openai", "api_key": "sk-test", "endpoint": "embeddings"}
)


class EndpointCallTest(unittest.TestCase):
    def test_sends_json_with_connection_url_and_auth_headers(self):
        self.assertEqual(CONNECTION.family, "embeddings")
        self.assertEqual(CONNECTION.api_style, "openai_embeddings")
        seen = {}

        def fetch(url, init):
            seen["url"] = url
            seen["init"] = init
            return EndpointFetchResponse(200, b'{"data":[{"embedding":[0.1]}]}', {"content-type": "application/json"})

        response = call_endpoint(
            CONNECTION, json={"model": "text-embedding-3-small", "input": "hi"}, fetch=fetch
        )
        self.assertEqual(seen["url"], CONNECTION.url)
        self.assertEqual(seen["init"]["method"], "POST")
        self.assertEqual(seen["init"]["headers"]["Authorization"], "Bearer sk-test")
        self.assertEqual(seen["init"]["headers"]["content-type"], "application/json")
        self.assertEqual(
            seen["init"]["body"], json.dumps({"model": "text-embedding-3-small", "input": "hi"}).encode()
        )
        self.assertEqual(response.status, 200)
        self.assertTrue(response.ok)
        self.assertEqual(response.json(), {"data": [{"embedding": [0.1]}]})
        self.assertEqual(response.text(), '{"data":[{"embedding":[0.1]}]}')
        self.assertIsInstance(response.body, bytes)

    def test_sends_binary_bodies_and_replaces_the_chat_content_type(self):
        seen = {}

        def fetch(url, init):
            seen["url"] = url
            seen["init"] = init
            return EndpointFetchResponse(200, b"audio-bytes", {})

        audio = b"\x01\x02\x03"
        response = call_endpoint(
            CONNECTION,
            body=audio,
            headers={"Content-Type": "audio/mpeg"},
            query={"alt": "raw"},
            fetch=fetch,
        )
        self.assertEqual(seen["init"]["body"], audio)
        content_types = [name for name in seen["init"]["headers"] if name.lower() == "content-type"]
        self.assertEqual(len(content_types), 1)
        self.assertEqual(seen["init"]["headers"][content_types[0]], "audio/mpeg")
        self.assertEqual(seen["url"], CONNECTION.url + "?alt=raw")
        self.assertEqual(response.text(), "audio-bytes")

    def test_non_2xx_responses_are_returned_and_json_with_body_is_rejected(self):
        response = call_endpoint(
            CONNECTION, json={"input": "x"}, fetch=lambda u, i: EndpointFetchResponse(400, b'{"error":"bad"}', {})
        )
        self.assertFalse(response.ok)
        self.assertEqual(response.status, 400)
        with self.assertRaises(ModelConfigError) as ctx:
            call_endpoint(CONNECTION, json={"input": "x"}, body="x")
        self.assertEqual(ctx.exception.code, "INVALID_PARAM")

    def test_get_omits_the_body(self):
        seen = {}

        def fetch(url, init):
            seen["init"] = init
            return EndpointFetchResponse(200, b"{}", {})

        call_endpoint(CONNECTION, method="GET", fetch=fetch)
        self.assertEqual(seen["init"]["method"], "GET")
        self.assertNotIn("body", seen["init"])


if __name__ == "__main__":
    unittest.main()
