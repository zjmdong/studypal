import json,time,http.server
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self,*a): pass
    def do_POST(self):
        n=int(self.headers.get('content-length',0)); body=self.rfile.read(n)
        print(self.path,n,flush=True)
        self.send_response(200)
        if 'transcriptions' in self.path:
            b=json.dumps({"text":"这一步怎么来的"}).encode()
            self.send_header('content-type','application/json');self.send_header('content-length',str(len(b)));self.end_headers();self.wfile.write(b);return
        self.send_header('content-type','text/event-stream');self.end_headers()
        def send(delta,finish=None):
            self.wfile.write(("data: "+json.dumps({"choices":[{"index":0,"delta":delta,"finish_reason":finish}]})+"\n\n").encode());self.wfile.flush()
        # A question with this word gets some thinking first. It only shows if the student turned thinking on.
        if '认真想' in json.dumps(json.loads(body),ensure_ascii=False):
            for t in ["先看条件，","$x^2=4$ 有两个解。\n\n","要提醒学生","别漏掉负的那个。"]*4: send({"reasoning_content":t});time.sleep(.05)
        T=json.dumps({"sentences":[{"display":"先看左边：$x^2=4$。","speech":"先看左边，x方等于四。"},{"display":"两边**开方**。","speech":"两边开方。"}]},ensure_ascii=False)
        for t in [T[i:i+6] for i in range(0,len(T),6)]:
            self.wfile.write(("data: "+json.dumps({"choices":[{"index":0,"delta":{"content":t},"finish_reason":None}]})+"\n\n").encode());self.wfile.flush();time.sleep(.05)
        self.wfile.write(("data: "+json.dumps({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})+"\n\ndata: [DONE]\n\n").encode())
http.server.ThreadingHTTPServer(('127.0.0.1',18765),H).serve_forever()
