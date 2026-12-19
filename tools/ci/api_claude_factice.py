#!/usr/bin/env python3
"""API locale factice pour les bancs de Claude Code. Aucun compte, aucun reseau.

    api_claude_factice.py PORT JOURNAL

Premier tour : demande l'outil Bash. Second tour : renvoie REPONSE_FACTICE_OK et
journalise le resultat de l'outil ; `encore` obtient SECONDE_REPONSE_OK. Ne juge pas la version du client : c'est
l'API reelle qui le fait, et seul un essai reel le prouve.
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# Ni `rm` ni `cd` : le garde-fou de Claude Code les refuse sans accord humain.
COMMANDE = ("git --version; rg --version | head -1; git init -q /tmp/depot && "
            "echo bonjour > /tmp/depot/f && git -C /tmp/depot add f && "
            "git -C /tmp/depot -c user.name=b -c user.email=b@b commit -qm essai && "
            "echo COMMITS_$(git -C /tmp/depot log --oneline | wc -l) && rg -c bonjour /tmp/depot/f; "
            "echo OUTIL_$((40+2))")


class Api(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def rend(self, corps, genre="application/json"):
        self.send_response(200)
        self.send_header("content-type", genre)
        self.send_header("content-length", str(len(corps)))
        self.end_headers()
        self.wfile.write(corps)

    def do_GET(self):
        self.rend(b"{}")

    def do_HEAD(self):
        self.rend(b"")

    def do_POST(self):
        brut = self.rfile.read(int(self.headers.get("content-length", 0)))
        if "/v1/messages" not in self.path or "count_tokens" in self.path:
            return self.rend(b'{"input_tokens":5}')
        d = json.loads(brut or b"{}")
        resultats = [c for m in d.get("messages", []) if isinstance(m.get("content"), list)
                     for c in m["content"] if c.get("type") == "tool_result"]
        self.server.note(f"REQUETE agent={self.headers.get('user-agent')} modele={d.get('model')}")
        usage = {"input_tokens": 1, "output_tokens": 1}
        suite = [("message_start", {"message": {
            "id": "msg_1", "type": "message", "role": "assistant", "model": d.get("model"), "content": [],
            "stop_reason": None, "stop_sequence": None, "usage": usage}})]
        if d.get("tools") and not resultats:
            self.server.appels += 1
            bloc = {"type": "tool_use", "id": f"toolu_{self.server.appels}", "name": "Bash", "input": {}}
            delta = {"type": "input_json_delta",
                     "partial_json": json.dumps({"command": COMMANDE, "description": "essai"})}
            fin = "tool_use"
        else:
            # L'historique revient a chaque tour : ne noter qu'un resultat neuf.
            neufs = {r["tool_use_id"] for r in resultats} - self.server.notes
            if neufs:
                self.server.notes |= neufs
                self.server.note("OUTIL " + json.dumps(resultats, ensure_ascii=False))
            bloc = {"type": "text", "text": ""}
            # Le second echange du mode interactif, apres le repos (terminal-probe).
            derniere = json.dumps(d.get("messages", [])[-1:])
            texte = "SECONDE_REPONSE_OK" if '"encore' in derniere else "REPONSE_FACTICE_OK"
            delta, fin = {"type": "text_delta", "text": texte}, "end_turn"
        suite += [("content_block_start", {"index": 0, "content_block": bloc}),
                  ("content_block_delta", {"index": 0, "delta": delta}),
                  ("content_block_stop", {"index": 0}),
                  ("message_delta", {"delta": {"stop_reason": fin, "stop_sequence": None},
                                     "usage": {"output_tokens": 5}}),
                  ("message_stop", {})]
        self.rend("".join(f"event: {n}\ndata: {json.dumps({'type': n, **v})}\n\n"
                          for n, v in suite).encode(), "text/event-stream")


if __name__ == "__main__":
    serveur = ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Api)
    journal = open(sys.argv[2], "a", encoding="utf-8", buffering=1)
    serveur.appels, serveur.notes = 0, set()
    serveur.note = lambda texte: journal.write(texte + "\n")
    serveur.serve_forever()
