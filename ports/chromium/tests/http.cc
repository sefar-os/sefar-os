// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#include <stdio.h>

#include <string>

#include "base/at_exit.h"
#include "base/base_paths.h"
#include "base/command_line.h"
#include "base/feature_list.h"
#include "base/files/file_path.h"
#include "base/i18n/icu_util.h"
#include "base/path_service.h"
#include "base/run_loop.h"
#include "base/task/single_thread_task_executor.h"
#include "base/task/thread_pool/thread_pool_instance.h"
#include "net/base/io_buffer.h"
#include "net/base/net_errors.h"
#include "net/proxy_resolution/configured_proxy_resolution_service.h"
#include "net/url_request/url_request.h"
#include "net/url_request/url_request_context.h"
#include "net/url_request/url_request_context_builder.h"
#include "url/gurl.h"

namespace {
class Reader final : public net::URLRequest::Delegate {
 public:
  int Fetch(net::URLRequestContext& context) {
    auto request = context.CreateRequest(GURL("http://127.0.0.1/"),
                                         net::DEFAULT_PRIORITY, this);
    request->Start();
    loop_.Run();
    return result_;
  }

  void OnResponseStarted(net::URLRequest* request, int error) override {
    if (error != net::OK || request->GetResponseCode() != 200) {
      fprintf(stderr, "[Sefar] HTTP failed, net error %d\n", error);
      loop_.Quit();
      return;
    }
    OnReadCompleted(request, request->Read(buffer_.get(), buffer_->size()));
  }

  void OnReadCompleted(net::URLRequest* request, int count) override {
    while (count > 0) {
      if (body_.size() + static_cast<size_t>(count) > 65536) {
        loop_.Quit();
        return;
      }
      body_.append(buffer_->data(), static_cast<size_t>(count));
      count = request->Read(buffer_.get(), buffer_->size());
    }
    if (count == net::ERR_IO_PENDING)
      return;
    if (count == 0 && body_.find("<title>Sefar OS httpd</title>") !=
                          std::string::npos) {
      puts("[Sefar] Chromium URLRequest HTTP 200 passed");
      result_ = 0;
    }
    loop_.Quit();
  }

 private:
  base::RunLoop loop_;
  scoped_refptr<net::IOBufferWithSize> buffer_ =
      base::MakeRefCounted<net::IOBufferWithSize>(4096);
  std::string body_;
  int result_ = 2;
};
}  // namespace

int main(int argc, char** argv) {
  base::AtExitManager exit_manager;
  base::CommandLine::Init(argc, argv);
  base::FeatureList::InitInstance("", "");
  if (!base::PathService::Override(base::DIR_ASSETS, base::FilePath("/bin")) ||
      !base::i18n::InitializeICU())
    return 1;
  base::SingleThreadTaskExecutor executor(base::MessagePumpType::IO);
  base::ThreadPoolInstance::CreateAndStartWithDefaultParams("Sefar");
  int result;
  {
    net::URLRequestContextBuilder builder;
    builder.DisableHttpCache();
    builder.set_proxy_resolution_service(
        net::ConfiguredProxyResolutionService::CreateDirect());
    auto context = builder.Build();
    Reader reader;
    result = reader.Fetch(*context);
  }
  base::ThreadPoolInstance::Get()->Shutdown();
  return result;
}
