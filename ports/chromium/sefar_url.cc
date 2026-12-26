#include <cstdio>
#include <string_view>

#include "build/build_config.h"
#include "url/third_party/mozilla/url_parse.h"

#if !BUILDFLAG(IS_SEFAR) || BUILDFLAG(IS_LINUX) || !BUILDFLAG(IS_POSIX)
#error Wrong Chromium platform for Sefar
#endif

// Show component boundaries. This does not canonicalize or validate a URL.
int main(int argc, char** argv) {
  if (argc != 2) {
    std::fprintf(stderr, "usage: sefar-url HTTP_OR_HTTPS_URL\n");
    return 2;
  }
  const std::string_view spec(argv[1]);
  const auto parsed = url::ParseStandardUrl(spec);
  auto scheme = parsed.scheme.is_valid() ? parsed.scheme.AsViewOn(spec)
                                         : std::string_view();
  if ((scheme != "https" && scheme != "http") || !parsed.host.is_nonempty()) {
    std::fprintf(stderr, "expected an http or https URL with a host\n");
    return 1;
  }
  auto print = [&](const char* name, const url::Component& part) {
    if (part.is_valid())
      std::printf("%s = %.*s\n", name, part.len, part.AsViewOn(spec).data());
  };
  print("scheme", parsed.scheme);
  print("host", parsed.host);
  print("port", parsed.port);
  print("path", parsed.path);
  print("query", parsed.query);
  print("fragment", parsed.ref);
}
