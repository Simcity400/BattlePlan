"""Writes the settings that `proxies` reads on both sides: python proxies.py FILE

Every kind of address and exception the Rust library tells apart, and every character of ASCII in each place it can stand in."""
import sys

ADDRESSES = """
http://proxy:8080
HTTPS://Proxy.Example
proxy
proxy:3128
proxy:3128/
http://proxy:3128/way?x#y
http://name:word@proxy:1
http://name@proxy
http://:word@proxy
http://name:@proxy
http://na%40me:wo%3Ard%25@proxy:99
http://na+me:w%C3%A9@proxy
http://name:%ff@proxy
http://name:%zz%4@proxy
http://a@b:c@proxy:7
http://a:b:c@proxy:7
http://proxy:0
http://proxy:65535
http://proxy:65536
http://proxy:+80
http://proxy:
http://proxy:x
http://proxy:1:2
http://[::1]:3128
http://[::1]
http://n:w@[fe80::1%25eth0]:3
[::1]:9
http://[::1
http://::1]
http://[[::1]]
http://a:b:c:d:e:f:g:h:i@proxy
http://a:b:c:d:e:f:g:h:i:j@proxy
http://proxy%20x
http://user@
http://@
http://@proxy
http://
http:/proxy
http:proxy
://proxy
//proxy
/
*
?
#
a
ftp://proxy
socks://proxy
socks4://proxy:5
socks4a://proxy
socks5://name:word@proxy
SOCKS5H://proxy
socks6://proxy
 http://proxy
http://proxy 
""".strip("\n").split("\n") + ["", "http://pr\u00f6xy", "http://n\u00e4me@proxy"]
EXCEPTIONS = """
*
example.com
Example.COM
.example.com
*.example.com
*example.com
*.EXAMPLE.com
*ample.com
www*
www.
www.*
ww*
*www*
com
other,www.example.com
other, www.example.com
 www.example.com
www.example.com 
,,
.
**
[::1]
::1
www.example.com.
a.very.long.name.that.is.longer.than.the.host.itself.example.com
""".strip("\n").split("\n") + ["", "\u00f6*", "*\u00f6"]
HOSTS = ["www.example.com", "example.com", "WWW.Example.com", "[::1]", "127.0.0.1"]


SERVERS = """
proxy:8080
proxy
proxy/
proxy:80//
proxy:+80
proxy:
proxy:x
proxy:65536
proxy:1:2
http=one:1;https=two:2
https=two:2;http=one:1
http=one:1
ftp=one:1;socks=two:2
 https=two:2
ftp=x:1; http=one:1
https =two:2;http=one:1
https=http://two:2/
http=https://one
http=one:1=2
HTTPS=two:2
http://proxy:3128
https://proxy
HTTP://proxy
socks://proxy:1
://proxy:1
//proxy:1
proxy:80;other:90
[::1]:3128
[::1]
::1
[[::1]]:5
]x[:5
:80
name:word@proxy:8
name@proxy:8
a b:1
""".strip("\n").split("\n") + ["", " ", "\u3000proxy:1\u3000", "pr\u00f6xy:1", "p" * 700 + ":1"]
PASTS = ["-", "", "<local>", "*.example.com;<local>", "www.*; example.com", "www.example.com,other", "*", " ; ", "WWW.EXAMPLE.COM", "x;" * 400 + "example.com", "[::1]", "::1"]


def system(path):
    """The settings of Windows' registry: `#` begins a number, `-` is no value. Two words are the colour of the taskbar."""
    lines = [f"#1\t{server}\t-\twww.example.com" for server in SERVERS]
    lines += [f"{on}\tproxy:8080\t-\twww.example.com" for on in ("-", "#0", "#1", "#2", "1", "")]
    lines += ["#1\t-\t-\twww.example.com", "#1\t#5\t-\twww.example.com", "#1\tproxy:1\t#5\twww.example.com"]
    lines += [f"#1\tproxy:1\t{past}\t{host}" for past in PASTS for host in (*HOSTS, "localhost", "LocalHost")]
    lines += [f"light\t{value}" for value in ("-", "#0", "#1", "#2", "1", "")]
    with open(path, "w", encoding="utf-8", newline="\n") as file:
        file.write("\n".join(lines) + "\n")


def main(path):
    lines = [f"{address}\t-\t-\t-\twww.example.com" for address in ADDRESSES]
    for places in (("-", "http://two:2", "http://three:3"), ("bad proxy", "http://two:2", "-"), ("", "", "http://three:3"), ("http://one:1", "http://two:2", "-"), ("-", "-", "-"), ("-", "ftp://x", "-")):
        lines.append("\t".join((*places, "-", "www.example.com")))
    lines += [f"http://proxy\t-\t-\t{exception}\t{host}" for exception in EXCEPTIONS for host in HOSTS]
    for code in range(1, 128):
        sign = chr(code)
        if sign in "\t\n\r":
            continue
        for address in (f"http://a{sign}b:5", f"http://n{sign}m:w{sign}d@proxy", f"http://proxy/a{sign}b", f"http://proxy?a{sign}b", f"{sign}b", f"ht{sign}tp://proxy"):
            lines.append(f"{address}\t-\t-\t-\twww.example.com")
    with open(path, "w", encoding="utf-8", newline="\n") as file:
        file.write("\n".join(lines) + "\n")
    return len(lines)


if __name__ == "__main__":
    print(main(sys.argv[1]), "settings")
