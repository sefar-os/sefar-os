// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

// Sefar Browser. One native Aura host owns a local toolbar and independent
// Chromium WebContents for the tabs. No page shares the toolbar's context.
#include "sefar_downloads.h"
#include "sefar_egl_probe.h"
#include "sefar_passwords.h"
#include "sefar_pdf.h"
#include "sefar_permissions.h"
#include "sefar_picker.h"
#include "sefar_services.h"
#include "sefar_store.h"
#include <algorithm>
#include <iterator>
#include <map>
#include <memory>
#include <optional>
#include <set>
#include <utility>

#include "base/command_line.h"
#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/scoped_native_library.h"
#include "ui/ozone/platform/sefar/sefar_appearance.h"
#include "ui/ozone/platform/sefar/sefar_desktop.h"
#include "ui/ozone/platform/sefar/sefar_frames.h"
#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/process/process.h"
#include "base/strings/escape.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/single_thread_task_runner.h"
#include "base/task/thread_pool.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "components/printing/browser/headless/headless_print_manager.h"
#include "components/printing/browser/print_to_pdf/pdf_print_result.h"
#include "components/printing/browser/print_to_pdf/pdf_print_utils.h"
#include "content/public/app/content_main.h"
#include "content/public/browser/browsing_data_remover.h"
#include "content/public/browser/context_menu_params.h"
#include "content/public/browser/file_select_listener.h"
#include "content/public/browser/host_zoom_map.h"
#include "content/public/browser/javascript_dialog_manager.h"
#include "content/public/browser/message_port_provider.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/navigation_entry.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/network_service_util.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/media_stream_request.h"
#include "content/public/browser/web_contents_delegate.h"
#include "media/audio/audio_device_description.h"
#include "third_party/blink/public/common/mediastream/media_stream_request.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/common/content_switches.h"
#include "content/public/common/isolated_world_ids.h"
#include "headless/lib/browser/headless_browser_context_impl.h"
#include "headless/lib/browser/headless_browser_impl.h"
#include "headless/lib/browser/headless_focus_client.h"
#include "headless/lib/browser/headless_window_parenting_client.h"
#include "headless/lib/headless_content_main_delegate.h"
#include "headless/public/headless_shell.h"
#include "third_party/blink/public/common/context_menu_data/edit_flags.h"
#include "third_party/blink/public/common/input/web_keyboard_event.h"
#include "third_party/blink/public/common/page/page_zoom.h"
#include "third_party/blink/public/common/web_preferences/web_preferences.h"
#include "third_party/blink/public/mojom/choosers/file_chooser.mojom.h"
#include "third_party/blink/public/mojom/context_menu/context_menu.mojom.h"
#include "third_party/blink/public/mojom/frame/find_in_page.mojom.h"
#include "third_party/blink/public/mojom/mediastream/media_stream.mojom.h"
#include "third_party/skia/include/core/SkColor.h"
#include "ui/aura/client/default_capture_client.h"
#include "ui/aura/window.h"
#include "ui/aura/window_tree_host_observer.h"
#include "ui/aura/window_tree_host_platform.h"
#include "ui/base/clipboard/scoped_clipboard_writer.h"
#include "ui/display/types/display_constants.h"
#include "ui/events/event.h"
#include "ui/events/event_handler.h"
#include "ui/platform_window/platform_window.h"
#include "ui/platform_window/platform_window_init_properties.h"
#include "url/origin.h"

#if defined(SEFAR_WEBGL_PREVIEW)
#include <time.h>

// The static Sefar build has no platform-specific ANGLE system_utils file.
namespace angle {
std::string GetExecutablePath() {
  return "/bin/sefar-browser";
}
double GetCurrentSystemTime() {
  timespec now{};
  clock_gettime(CLOCK_MONOTONIC, &now);
  return static_cast<double>(now.tv_sec) + now.tv_nsec * 1e-9;
}
}  // namespace angle
#endif

namespace headless {
namespace {
using content::WebContents;
using content::NavigationController;
constexpr char kGpuPage[] = "file:///bin/sefar-ui/gpu.html";
constexpr char kGpuAddress[] = "sefar://gpu";
constexpr char kInterface[] = "file:///bin/sefar-ui/index.html?native=1";
constexpr size_t kMaxTabs = 64;
// Where the scripts for saved passwords run, apart from the page's own.
constexpr int32_t kPasswordWorld = content::ISOLATED_WORLD_ID_CONTENT_END + 3;
// The same for what the graphics page is told.
constexpr int32_t kMeterWorld = kPasswordWorld + 1;

// This port runs Viz in-process. Asking Ozone for EGL without a provider
// can terminate the whole browser before the first window is presented.
// Probe only system libraries, never a path supplied by a page or argument.
bool HasNativeEGLBindings() {
  const base::FilePath gles_path("/lib/libGLESv2.so.2");
  const base::FilePath egl_path("/lib/libEGL.so.1");
  if (!base::PathExists(gles_path) || !base::PathExists(egl_path))
    return false;
  base::ScopedNativeLibrary gles(gles_path);
  base::ScopedNativeLibrary egl(egl_path);
  return gles.is_valid() && egl.is_valid() &&
         sefar_egl::Probe(
             [&](const char* name) { return egl.GetFunctionPointer(name); },
             [&](const char* name) { return gles.GetFunctionPointer(name); });
}

class Tab;

// A page's message box: alert, confirm, prompt, or leaving a page that has
// unsaved work ("leave", "reload").
struct Question {
  int id = 0;
  std::string kind;
  std::string site;
  std::u16string text;
  std::u16string answer;
  bool repeated = false;
  content::JavaScriptDialogManager::DialogClosedCallback done;
  // For what a site may do ("may-..."): the answer, and whether to keep it.
  base::OnceCallback<void(bool yes, bool keep)> allowed;
};

// What a tab tells the window that holds it.
class TabHost {
 public:
  virtual void TabListens(content::RenderFrameHost* frame,
                          base::OnceCallback<void(bool)> done) = 0;
  virtual bool SiteMayListen(const url::Origin& site) = 0;
  virtual const sefar_browser::Passwords& SavedLogins() const = 0;
  virtual void TabChanged(Tab* tab) = 0;
  virtual void TabVisited(Tab* tab) = 0;
  virtual void TabTitled(Tab* tab) = 0;
  virtual void TabExited() = 0;
  virtual bool TabShown(const Tab* tab) const = 0;
  virtual bool TabRoom() const = 0;
  virtual WebContents* TabOpens(std::unique_ptr<WebContents> contents,
                                bool in_front) = 0;
  virtual void TabMenu(Tab* tab) = 0;
  virtual void TabFound(Tab* tab, int count, int current) = 0;
  virtual void TabZooms(Tab* tab, int step) = 0;
  // The page asked to close, or agreed to.
  virtual void TabCloses(Tab* tab) = 0;
  // The answer of a page asked whether it may close.
  virtual void TabMayClose(Tab* tab, bool yes) = 0;
  // The page wants the whole screen, or gives it back.
  virtual void TabFills(Tab* tab, bool on) = 0;
  virtual bool TabFull(const Tab* tab) const = 0;
  virtual void TabPicks(Tab* tab,
                        scoped_refptr<content::FileSelectListener> listener,
                        const blink::mojom::FileChooserParams& params) = 0;

 protected:
  virtual ~TabHost() = default;
};

class Tab : public content::WebContentsObserver,
            public content::WebContentsDelegate,
            public content::JavaScriptDialogManager {
 public:
  Tab(TabHost* host, std::unique_ptr<WebContents> contents)
      : host_(host), contents_(std::move(contents)) {
    Observe(contents_.get());
    contents_->SetDelegate(this);
    HeadlessPrintManager::CreateForWebContents(contents_.get());
  }
  ~Tab() override {
    Answer(false, u"", false);
    Observe(nullptr);
    contents_->SetDelegate(nullptr);
  }

  static bool IsOpenable(const GURL& url) { return url.SchemeIsHTTPOrHTTPS(); }

  WebContents* OpenURLFromTab(
      WebContents* source, const content::OpenURLParams& params,
      base::OnceCallback<void(content::NavigationHandle&)> callback) override {
    if (!IsOpenable(params.url))
      return nullptr;
    WebContents* target = source;
    switch (params.disposition) {
      case ui::mojom::WindowOpenDisposition::kCurrentTab:
        break;
      case ui::mojom::WindowOpenDisposition::kNewForegroundTab:
      case ui::mojom::WindowOpenDisposition::kNewBackgroundTab:
      case ui::mojom::WindowOpenDisposition::kNewPopup:
      case ui::mojom::WindowOpenDisposition::kNewWindow:
      case ui::mojom::WindowOpenDisposition::kSingletonTab:
        if (!params.user_gesture) {
          Block(params.url);
          return nullptr;
        }
        if (!host_->TabRoom())
          return nullptr;
        target = host_->TabOpens(
            WebContents::Create(
                WebContents::CreateParams(contents_->GetBrowserContext())),
            params.disposition !=
                ui::mojom::WindowOpenDisposition::kNewBackgroundTab);
        break;
      default:
        return nullptr;
    }
    auto handle = target->GetController().LoadURLWithParams(
        NavigationController::LoadURLParams(params));
    if (handle && callback)
      std::move(callback).Run(*handle);
    return target;
  }

  // window.open, and links with a target. Chromium has made the page.
  WebContents* AddNewContents(WebContents* source,
                              std::unique_ptr<WebContents> made,
                              const GURL& url,
                              WindowOpenDisposition disposition,
                              const blink::mojom::WindowFeatures& features,
                              bool user_gesture,
                              bool* was_blocked) override {
    // Without a click it is an advertisement, or worse.
    if (!user_gesture || !host_->TabRoom()) {
      if (was_blocked)
        *was_blocked = true;
      Block(url);
      return nullptr;
    }
    return host_->TabOpens(
        std::move(made),
        disposition != WindowOpenDisposition::kNewBackgroundTab);
  }
  const GURL& blocked() const { return blocked_; }
  void ForgetBlocked() { blocked_ = GURL(); }

  void CloseContents(WebContents*) override { host_->TabCloses(this); }
  using content::WebContentsObserver::BeforeUnloadFired;
  void BeforeUnloadFired(WebContents*, bool proceed, bool* fire_unload) override {
    *fire_unload = proceed;
    host_->TabMayClose(this, proceed);
  }

  bool HandleContextMenu(content::RenderFrameHost& frame,
                         const content::ContextMenuParams& params) override {
    menu_ = std::make_unique<content::ContextMenuParams>(params);
    menu_frame_ = frame.GetGlobalId();
    host_->TabMenu(this);
    return true;
  }
  const content::ContextMenuParams* menu() const { return menu_.get(); }
  content::RenderFrameHost* menu_frame() const {
    return content::RenderFrameHost::FromID(menu_frame_);
  }
  void CloseMenu() {
    if (menu_)
      contents_->NotifyContextMenuClosed(GURL());
    menu_.reset();
  }

  void ContentsZoomChange(bool zoom_in) override {
    host_->TabZooms(this, zoom_in ? 1 : -1);
  }

  // A tab that shows a PDF, not a page of the web.
  sefar_browser::PdfView* pdf() const { return pdf_.get(); }
  void SetPdf(std::unique_ptr<sefar_browser::PdfView> pdf) {
    pdf_ = std::move(pdf);
  }

  void Find(const std::string& text, bool forward, bool again) {
    if (pdf_) {
      pdf_->Find(text, forward, again);
      return;
    }
    if (text.empty()) {
      StopFinding();
      return;
    }
    auto options = blink::mojom::FindOptions::New();
    options->forward = forward;
    options->new_session = !again;
    contents_->Find(base::UTF8ToUTF16(text), std::move(options), true,
                    [this](int id) { find_id_ = id; });
  }
  void StopFinding() {
    if (pdf_)
      return;
    find_id_ = 0;
    contents_->StopFinding(content::STOP_FIND_ACTION_KEEP_SELECTION);
  }
  void DidReceiveFindReply(int request_id, int matches, const gfx::Rect&,
                           int active, bool final_update) override {
    // Counts arrive piece by piece; -1 leaves the one before as it was.
    if (matches >= 0)
      found_ = matches;
    if (active >= 0)
      found_at_ = active;
    if (final_update && find_id_)
      host_->TabFound(this, found_, found_at_);
  }

  bool CanEnterFullscreenModeForTab(content::RenderFrameHost*) override {
    return host_->TabShown(this) && !question_;
  }
  void EnterFullscreenModeForTab(
      content::RenderFrameHost*,
      const blink::mojom::FullscreenOptions&) override {
    host_->TabFills(this, true);
  }
  void ExitFullscreenModeForTab(WebContents*) override {
    host_->TabFills(this, false);
  }
  bool IsFullscreenForTabOrPending(const WebContents*) override {
    return host_->TabFull(this);
  }
  void RunFileChooser(content::RenderFrameHost*,
                      scoped_refptr<content::FileSelectListener> listener,
                      const blink::mojom::FileChooserParams& params) override {
    host_->TabPicks(this, std::move(listener), params);
  }

  // The microphone. Cameras and the screen are never given.
  void RequestMediaAccessPermission(
      WebContents*,
      const content::MediaStreamRequest& request,
      content::MediaResponseCallback done) override {
    using Result = blink::mojom::MediaStreamRequestResult;
    using Kind = blink::mojom::MediaStreamType;
    const auto refuse = [](content::MediaResponseCallback done, Result why) {
      std::move(done).Run(blink::mojom::StreamDevicesSet(), why, nullptr);
    };
    auto* frame = content::RenderFrameHost::FromID(request.render_process_id,
                                                   request.render_frame_id);
    if (!frame || request.audio_type != Kind::DEVICE_AUDIO_CAPTURE ||
        request.video_type != Kind::NO_SERVICE) {
      refuse(std::move(done), Result::PERMISSION_DENIED);
      return;
    }
    // The engine has already looked for the device; there is only one.
    std::string id = media::AudioDeviceDescription::kDefaultDeviceId;
    if (!request.requested_audio_device_ids.empty() &&
        !request.requested_audio_device_ids[0].empty())
      id = request.requested_audio_device_ids[0];
    host_->TabListens(
        frame,
        base::BindOnce(
            [](base::WeakPtr<Tab> tab, std::string id,
               content::MediaResponseCallback done, bool yes) {
              if (!tab || !yes) {
                std::move(done).Run(blink::mojom::StreamDevicesSet(),
                                    Result::PERMISSION_DENIED, nullptr);
                return;
              }
              blink::mojom::StreamDevicesSet set;
              set.stream_devices.push_back(blink::mojom::StreamDevices::New());
              set.stream_devices[0]->audio_device = blink::MediaStreamDevice(
                  Kind::DEVICE_AUDIO_CAPTURE, id, "Microphone");
              std::move(done).Run(set, Result::OK,
                                  std::make_unique<Listening>(tab));
            },
            weak_tab_.GetWeakPtr(), std::move(id), std::move(done)));
  }
  bool CheckMediaAccessPermission(content::RenderFrameHost*,
                                  const url::Origin& site,
                                  blink::mojom::MediaStreamType type) override {
    return type == blink::mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE &&
           host_->SiteMayListen(site);
  }
  // Does the page listen now?
  bool listening() const { return listening_ > 0; }

  // May this site do something? Refused when it cannot be asked now.
  void AskSite(const std::string& kind,
               const url::Origin& site,
               base::OnceCallback<void(bool yes, bool keep)> allowed) {
    if (question_ || !host_->TabShown(this)) {
      std::move(allowed).Run(false, false);
      return;
    }
    Question question;
    question.kind = "may-" + kind;
    question.site = site.Serialize();
    question.allowed = std::move(allowed);
    Put(std::move(question));
  }
  // How many files the page took by itself since the person last touched it.
  int downloads() const { return downloads_; }
  void CountDownload() { ++downloads_; }
  void DidGetUserInteraction(const blink::WebInputEvent& event) override {
    using Kind = blink::WebInputEvent::Type;
    downloads_ = 0;
    if (event.GetType() == Kind::kMouseDown ||
        (event.GetType() == Kind::kRawKeyDown &&
         static_cast<const blink::WebKeyboardEvent&>(event).windows_key_code ==
             ui::VKEY_RETURN))
      ReadLogin();
  }

  // The site of the page in front, or an opaque one: it may have no password.
  url::Origin login_site() const {
    auto* frame = contents_->GetPrimaryMainFrame();
    const url::Origin site = frame->GetLastCommittedOrigin();
    return !pdf_ && !stopped_ && frame->IsRenderFrameLive() &&
                   sefar_browser::Passwords::Safe(site)
               ? site : url::Origin();
  }
  // What the person used to sign in, and has not said whether to save.
  const sefar_browser::Login* offer() const { return offer_ ? &*offer_ : nullptr; }
  std::optional<sefar_browser::Login> TakeOffer() {
    return std::exchange(offer_, std::nullopt);
  }

  // Message boxes. The page waits for the answer.
  content::JavaScriptDialogManager* GetJavaScriptDialogManager(
      WebContents*) override {
    return this;
  }
  void RunJavaScriptDialog(WebContents*, content::RenderFrameHost* frame,
                           content::JavaScriptDialogType type,
                           const std::u16string& text,
                           const std::u16string& answer,
                           DialogClosedCallback done,
                           bool* suppressed) override {
    // Only the page in front may ask, one question at a time.
    if (muted_ || question_ || !host_->TabShown(this)) {
      *suppressed = true;
      return;
    }
    const char* kind = type == content::JAVASCRIPT_DIALOG_TYPE_ALERT ? "alert"
                       : type == content::JAVASCRIPT_DIALOG_TYPE_CONFIRM
                           ? "confirm" : "prompt";
    Ask(kind, frame, text, answer, std::move(done));
  }
  void RunBeforeUnloadDialog(WebContents*, content::RenderFrameHost* frame,
                             bool is_reload, DialogClosedCallback done) override {
    if (question_ || !host_->TabShown(this)) {
      std::move(done).Run(true, u"");
      return;
    }
    Ask(is_reload ? "reload" : "leave", frame, u"", u"", std::move(done));
  }
  void CancelDialogs(WebContents*, bool reset_state) override {
    if (reset_state) {
      asked_ = 0;
      muted_ = false;
    }
    if (question_) {
      // The page is gone: only what a site may do still wants an answer.
      question_->done.Reset();
      Answer(false, u"", false);
      host_->TabChanged(this);
    }
  }
  const Question* question() const { return question_ ? &*question_ : nullptr; }
  void Answer(bool yes, const std::u16string& text, bool mute) {
    if (!question_)
      return;
    // The answer can close this tab: forget the question first.
    auto done = std::move(question_->done);
    auto allowed = std::move(question_->allowed);
    question_.reset();
    if (allowed) {
      std::move(allowed).Run(yes, mute);
      return;
    }
    muted_ = muted_ || mute;
    if (done)
      std::move(done).Run(yes, text);
  }

  bool stopped() const { return stopped_; }
  void PrimaryMainFrameRenderProcessGone(base::TerminationStatus status) override {
    stopped_ = true;
    LOG(ERROR) << "Sefar page renderer exited: status=" << int(status)
               << " code=" << contents_->GetCrashedErrorCode();
    host_->TabExited();
  }
  void DidStartLoading() override {
    if (stopped_) {
      stopped_ = false;
      host_->TabExited();
    }
    host_->TabChanged(this);
  }
  void DidFirstVisuallyNonEmptyPaint() override {
    LOG(INFO) << "Sefar page first nonempty paint";
  }
  void DidStopLoading() override { host_->TabChanged(this); }
  void TitleWasSet(content::NavigationEntry*) override {
    host_->TabTitled(this);
    host_->TabChanged(this);
  }
  void DidFinishNavigation(content::NavigationHandle* handle) override {
    if (handle->IsInPrimaryMainFrame()) {
      LOG(INFO) << "Sefar tab committed=" << handle->HasCommitted()
                << " net=" << handle->GetNetErrorCode()
                << " tls=" << handle->GetURL().SchemeIs("https");
      if (handle->HasCommitted() && !handle->IsErrorPage()) {
        if (!handle->IsSameDocument())
          blocked_ = GURL();
        if (handle->ShouldUpdateHistory())
          host_->TabVisited(this);
      }
      // Our own page about the graphics card, and no other.
      if (contents_->GetLastCommittedURL() == GURL(kGpuPage))
        meter_timer_.Start(FROM_HERE, base::Seconds(1), this, &Tab::ReadMeter);
      else
        meter_timer_.Stop();
      host_->TabChanged(this);
    }
  }

 private:
  void ReadMeter() {
    ui::sefar::AskMeter(
        base::BindOnce(&Tab::ShowMeter, weak_tab_.GetWeakPtr()));
  }
  void ShowMeter(const std::string& lines) {
    // The person may have gone on meanwhile.
    auto* frame = contents_->GetPrimaryMainFrame();
    const auto text = base::WriteJson(base::Value(lines));
    if (!text || frame->IsErrorDocument() ||
        frame->GetLastCommittedURL() != GURL(kGpuPage))
      return;
    // gpu.js puts it into words. A quoted string, so nothing in it runs.
    frame->ExecuteJavaScriptInIsolatedWorld(
        base::UTF8ToUTF16("document.getElementById('card').dataset.lines=" +
                          *text),
        base::DoNothing(), kMeterWorld);
  }

  void Block(const GURL& url) {
    if (!IsOpenable(url))
      return;
    blocked_ = url;
    host_->TabChanged(this);
  }
  void Ask(const char* kind, content::RenderFrameHost* frame,
           const std::u16string& text, const std::u16string& answer,
           DialogClosedCallback done) {
    Question question;
    question.kind = kind;
    question.site = frame->GetLastCommittedOrigin().host();
    question.text = text.substr(0, 2000);
    question.answer = answer.substr(0, 2000);
    question.repeated = asked_++ > 0;
    question.done = std::move(done);
    Put(std::move(question));
  }
  void Put(Question question) {
    static int next = 1;
    question.id = next++;
    // A page that fills the screen could draw a box of its own like ours.
    if (host_->TabFull(this))
      contents_->ExitFullscreen(true);
    question_.emplace(std::move(question));
    host_->TabChanged(this);
  }

  // Signing in: what is in the fields when the person presses Enter or a
  // button is kept for a minute at most. It is offered for saving only once
  // the page has taken it, which is when its field is gone.
  void ReadLogin() {
    const url::Origin site = login_site();
    if (site.opaque() || !host_->SavedLogins().available() ||
        host_->SavedLogins().Never(site))
      return;
    contents_->GetPrimaryMainFrame()->ExecuteJavaScriptInIsolatedWorld(
        base::UTF8ToUTF16(sefar_browser::Passwords::ReadScript()),
        base::BindOnce(&Tab::LoginRead, weak_tab_.GetWeakPtr(), site),
        kPasswordWorld);
  }
  void LoginRead(const url::Origin& site, base::Value value) {
    if (!value.is_dict())
      return;
    const auto& read = value.GetDict();
    if (read.FindBool("away").value_or(false)) {
      DropLogin();
      return;
    }
    const auto* from = read.FindString("site");
    const auto* name = read.FindString("name");
    const auto* password = read.FindString("password");
    // The page may have changed on the way.
    if (!from || !name || !password || *from != site.Serialize())
      return;
    sefar_browser::Login login{site, *name, *password};
    const auto names = host_->SavedLogins().Names(site);
    if (login.name.empty() && names.size() == 1)
      login.name = names[0];
    const auto saved = host_->SavedLogins().Find(site, login.name);
    if (!sefar_browser::Passwords::Fits(login) ||
        (saved && saved->password == login.password)) {
      DropLogin();
      return;
    }
    typed_ = std::move(login);
    login_looks_ = 0;
    login_timer_.Start(FROM_HERE, base::Seconds(1), this, &Tab::LookForLogin);
  }
  void LookForLogin() {
    auto* frame = contents_->GetPrimaryMainFrame();
    if (!typed_ || ++login_looks_ > 60 || stopped_ || frame->IsErrorDocument()) {
      DropLogin();
      return;
    }
    if (contents_->IsLoading())
      return;
    if (login_site().opaque()) {
      OfferLogin();
      return;
    }
    frame->ExecuteJavaScriptInIsolatedWorld(
        base::UTF8ToUTF16(sefar_browser::Passwords::AskScript()),
        base::BindOnce(&Tab::LoginLooked, weak_tab_.GetWeakPtr()), kPasswordWorld);
  }
  void LoginLooked(base::Value value) {
    if (!value.is_string())
      return;
    if (value.GetString() == "again")
      DropLogin();
    else if (value.GetString() == "gone")
      OfferLogin();
  }
  void OfferLogin() {
    if (!typed_)
      return;
    offer_ = std::move(typed_);
    DropLogin();
    host_->TabChanged(this);
  }
  void DropLogin() {
    typed_.reset();
    login_timer_.Stop();
  }

  // Lives as long as the page listens.
  class Listening final : public content::MediaStreamUI {
   public:
    explicit Listening(base::WeakPtr<Tab> tab) : tab_(std::move(tab)) {}
    ~Listening() override {
      if (started_ && tab_)
        tab_->Listens(-1);
    }
    gfx::NativeViewId OnStarted(base::RepeatingClosure,
                                SourceCallback,
                                const std::string&,
                                std::vector<content::DesktopMediaID>,
                                StateChangeCallback) override {
      if (!started_ && tab_)
        tab_->Listens(1);
      started_ = true;
      return 0;
    }
    void OnDeviceStoppedForSourceChange(const std::string&,
                                        const content::DesktopMediaID&,
                                        const content::DesktopMediaID&,
                                        bool) override {}
    void OnDeviceStopped(const std::string&,
                         const content::DesktopMediaID&) override {}

   private:
    base::WeakPtr<Tab> tab_;
    bool started_ = false;
  };
  void Listens(int change) {
    listening_ += change;
    host_->TabChanged(this);
  }

  const raw_ptr<TabHost> host_;
  int listening_ = 0;
  bool stopped_ = false;
  GURL blocked_;
  std::unique_ptr<content::ContextMenuParams> menu_;
  content::GlobalRenderFrameHostId menu_frame_;
  int find_id_ = 0;
  int found_ = 0;
  int found_at_ = 0;
  std::optional<Question> question_;
  int asked_ = 0;
  bool muted_ = false;
  int downloads_ = 0;
  std::optional<sefar_browser::Login> typed_;
  std::optional<sefar_browser::Login> offer_;
  int login_looks_ = 0;
  base::RepeatingTimer login_timer_;
  base::RepeatingTimer meter_timer_;
  std::unique_ptr<WebContents> contents_;
  std::unique_ptr<sefar_browser::PdfView> pdf_;
  base::WeakPtrFactory<Tab> weak_tab_{this};
};

class Browser : public content::WebContentsObserver,
                public aura::WindowTreeHostObserver,
                public TabHost,
                public ui::EventHandler {
 public:
  // Before Chromium starts. Empty: nothing is kept. |key|: for passwords.
  void Load(const base::FilePath& profile,
            const base::FilePath& home,
            std::string key) {
    profile_ = profile;
    home_ = home;
    store_.Load(profile);
    if (store_.saved())
      passwords_.Load(profile, std::move(key));
  }

  void Start(HeadlessBrowser* browser) {
    browser_ = browser;
    store_.Open();
    passwords_.Open();
    appearance_ = ui::sefar::AppearanceChanges().Add(
        base::BindRepeating(&Browser::AppearanceChanged, weak_.GetWeakPtr()));
    full_changes_ = ui::sefar::FullscreenChanges().Add(
        base::BindRepeating(&Browser::FullChanged, weak_.GetWeakPtr()));
    downloads_.Open(
        home_.Append("Downloads"),
        base::BindRepeating(&Browser::PublishDownloads, weak_.GetWeakPtr()),
        base::BindRepeating(&Browser::MayDownload, weak_.GetWeakPtr()));
    if (!profile_.empty())
      downloads_.ShowPdf(
          profile_.Append("Sefar").Append("pdf"),
          base::BindRepeating(&Browser::ReadPdf, weak_.GetWeakPtr()));
    permissions_.Open(
        base::BindRepeating(&sefar_browser::Store::Site, base::Unretained(&store_)),
        base::BindRepeating(&Browser::AskSite, weak_.GetWeakPtr()));
    HeadlessPrintManager::GetScriptedPrint() =
        base::BindRepeating(&Browser::PageWantsPrint, weak_.GetWeakPtr());
    sefar_browser::GetServices().downloads = &downloads_;
    sefar_browser::GetServices().permissions = &permissions_;
    HeadlessBrowserContext::CreateParams pages;
    if (!profile_.empty()) {
      pages.user_data_dir = profile_;
      pages.incognito_mode = false;
    }
    context_ = HeadlessBrowserContextImpl::From(
        browser_->CreateBrowserContext(std::move(pages)));
    browser_->SetDefaultBrowserContext(context_);
    downloads_.Watch(context_->GetDownloadManager());
    auto* zoom = content::HostZoomMap::GetDefaultForBrowserContext(context_);
    for (auto entry : store_.Zoom()) {
      if (auto level = entry.second.GetIfDouble())
        zoom->SetZoomLevelForHost(entry.first, *level);
    }
    zoom_changes_ = zoom->AddZoomLevelChangedCallback(
        base::BindRepeating(&Browser::ZoomChanged, weak_.GetWeakPtr()));
    HeadlessBrowserContext::CreateParams params;
    params.user_data_dir = base::FilePath();
    params.incognito_mode = true;
    params.block_new_web_contents = true;
    auto* local = HeadlessBrowserContextImpl::From(
        browser_->CreateBrowserContext(std::move(params)));

    ui::PlatformWindowInitProperties props(gfx::Rect(0, 0, 1180, 760));
    props.remove_standard_frame = true;
    host_ = std::make_unique<aura::WindowTreeHostPlatform>(std::move(props));
    host_->InitHost();
    host_->AddObserver(this);
    host_->platform_window()->SetTitle(u"Sefar Browser - Starting renderer");
    aura::client::SetFocusClient(host_->window(), &focus_);
    parent_ = std::make_unique<HeadlessWindowParentingClient>(host_->window());
    capture_ = std::make_unique<aura::client::DefaultCaptureClient>(host_->window());
    host_->window()->Show();
    local_ = local;
    host_->window()->AddPreTargetHandler(this);
    host_->Show();
    NewTabForStartup();
    LoadInterface();
  }

 private:
  void NewTabForStartup() {
    active_ = next_id_++;
    tabs_.emplace(active_, nullptr);
  }

  void LoadInterface() {
    Observe(nullptr);
    chrome_.reset();
    overlay_ = tall_ = false;
    last_state_.clear();
    last_data_.clear();
    picker_.reset();
    painted_ = toolbar_ready_ = false;
    chrome_ = WebContents::Create(WebContents::CreateParams(local_));
    ApplyScheme(chrome_.get());
    // Menus and message boxes are drawn over the page, which stays in sight.
    chrome_->SetPageBaseBackgroundColor(SK_ColorTRANSPARENT);
    Observe(chrome_.get());
    host_->window()->AddChild(chrome_->GetNativeView());
    chrome_->GetNativeView()->Show();
    chrome_->WasShown();
    Update();
    startup_.Start(FROM_HERE, base::Seconds(45), this, &Browser::CheckStartup);
    chrome_->GetController().LoadURLWithParams(
        NavigationController::LoadURLParams(GURL(kInterface)));
  }

  void CheckStartup() {
    if (painted_ && toolbar_ready_)
      return;
    if (!retried_ && !painted_ && tabs_.size() == 1 && !tabs_.begin()->second) {
      retried_ = true;
      LOG(WARNING) << "Sefar UI: no initial paint, restarting local view once";
      host_->platform_window()->SetTitle(u"Sefar Browser - Retrying startup");
      LoadInterface();
      return;
    }
    host_->platform_window()->SetTitle(painted_ ? u"Sefar Browser - Toolbar not ready"
                                                : u"Sefar Browser - Waiting for first frame");
  }
  void UpdateStartupTitle() {
    if (painted_ && toolbar_ready_) {
      startup_.Stop();
      host_->platform_window()->SetTitle(u"Sefar Browser");
    } else if (startup_.IsRunning()) {
      host_->platform_window()->SetTitle(painted_ ? u"Sefar Browser - Loading toolbar"
                                                  : u"Sefar Browser - Drawing interface");
    }
  }

  void FocusContents(WebContents* contents) {
    auto* focused = aura::client::GetFocusClient(host_->window())->GetFocusedWindow();
    if (focused && contents->GetNativeView()->Contains(focused))
      return;
    contents->Focus();
    if (auto* view = contents->GetRenderWidgetHostView())
      view->Focus();
  }

  void OnMouseEvent(ui::MouseEvent* event) override {
    if (event->type() != ui::EventType::kMousePressed || tabs_.empty())
      return;
    // Aura headless has no desktop activation client to switch keyboard
    // focus between the toolbar and the page when the pointer crosses them.
    auto& tab = tabs_.at(active_);
    FocusContents(tab && !tab->stopped() && !Covered() && event->root_location().y() >= Top()
                      ? tab->web_contents() : chrome_.get());
  }

  void OnKeyEvent(ui::KeyEvent* event) override {
    if (event->type() == ui::EventType::kKeyPressed && full_ && !Covered() &&
        event->key_code() == ui::VKEY_ESCAPE) {
      event->StopPropagation();
      Later(&Browser::LeaveFull);
      return;
    }
    if (event->type() != ui::EventType::kKeyPressed || !event->IsControlDown() ||
        event->IsAltDown() || tabs_.empty())
      return;
    if (Covered()) {
      // Pressed while a box is closing: the address is next, not the page.
      if (event->key_code() == ui::VKEY_L)
        address_asked_ = base::TimeTicks::Now();
      return;
    }
    base::DictValue command;
    switch (event->key_code()) {
      case ui::VKEY_L:
        if (auto* focused = aura::client::GetFocusClient(host_->window())->GetFocusedWindow();
            focused && chrome_->GetNativeView()->Contains(focused)) {
          // Let the DOM select synchronously before the next character.
          return;
        }
        FocusContents(chrome_.get());
        Publish(true);
        break;
      case ui::VKEY_D: Tell("star"); break;
      case ui::VKEY_F:
        FocusContents(chrome_.get());
        Tell("find");
        break;
      case ui::VKEY_H: Tell("history"); break;
      case ui::VKEY_OEM_PLUS: command.Set("action", "zoom"); command.Set("step", 1); break;
      case ui::VKEY_OEM_MINUS: command.Set("action", "zoom"); command.Set("step", -1); break;
      case ui::VKEY_0: command.Set("action", "zoom"); command.Set("step", 0); break;
      case ui::VKEY_P: command.Set("action", "print"); break;
      case ui::VKEY_T: command.Set("action", "newTab"); break;
      case ui::VKEY_W: command.Set("action", "closeTab"); break;
      case ui::VKEY_R: command.Set("action", "reload"); break;
      case ui::VKEY_1:
      case ui::VKEY_2:
      case ui::VKEY_3:
      case ui::VKEY_4:
      case ui::VKEY_5:
      case ui::VKEY_6:
      case ui::VKEY_7:
      case ui::VKEY_8:
      case ui::VKEY_9: {
        const size_t index = event->key_code() == ui::VKEY_9
                                 ? tabs_.size() - 1
                                 : event->key_code() - ui::VKEY_1;
        if (index >= tabs_.size())
          return;
        auto it = tabs_.begin();
        std::advance(it, index);
        command.Set("action", "selectTab");
        command.Set("id", it->first);
        break;
      }
      case ui::VKEY_TAB: {
        auto it = tabs_.find(active_);
        if (event->IsShiftDown()) {
          if (it == tabs_.begin())
            it = tabs_.end();
          --it;
        } else if (++it == tabs_.end()) {
          it = tabs_.begin();
        }
        command.Set("action", "selectTab");
        command.Set("id", it->first);
        break;
      }
      default: return;
    }
    if (full_)
      Later(&Browser::LeaveFull);
    event->StopPropagation();
    if (!command.empty())
      browser_->BrowserMainThread()->PostTask(
          FROM_HERE, base::BindOnce(&Browser::Command, weak_.GetWeakPtr(),
                                    std::move(command)));
  }

  void OnHostResized(aura::WindowTreeHost*) override { Layout(); }
  void OnHostCloseRequested(aura::WindowTreeHost*) override {
    browser_->BrowserMainThread()->PostTask(
        FROM_HERE, base::BindOnce(&Browser::AskToQuit, weak_.GetWeakPtr()));
  }
  // Pages with unsaved work are asked first, one after the other.
  void AskToQuit() {
    if (downloads_.Running() && !drop_downloads_) {
      LeaveFull();
      Tell("unfinished");
      return;
    }
    for (auto& [id, tab] : tabs_) {
      if (!tab || tab->stopped() || agreed_.contains(id) ||
          !tab->web_contents()->NeedToFireBeforeUnload())
        continue;
      if (quitting_ && active_ == id)
        return;  // Still waiting for its answer.
      quitting_ = true;
      active_ = id;
      Update();
      tab->web_contents()->DispatchBeforeUnload(false);
      return;
    }
    Quit();
  }
  void Quit() {
    picker_.reset();
    downloads_.Stop();
    store_.Flush();
    full_changes_ = {};
    zoom_changes_ = {};
    appearance_ = {};
    startup_.Stop();
    weak_.InvalidateWeakPtrs();
    host_->window()->RemovePreTargetHandler(this);
    host_->RemoveObserver(this);
    Observe(nullptr);
    tabs_.clear();
    chrome_.reset();
    capture_.reset();
    parent_.reset();
    aura::client::SetFocusClient(host_->window(), nullptr);
    host_.reset();
    local_ = nullptr;
    context_ = nullptr;
    browser_.ExtractAsDangling()->Shutdown();
  }

  void DOMContentLoaded(content::RenderFrameHost* frame) override {
    if (frame == chrome_->GetPrimaryMainFrame()) {
      PublishData();
      Update();
    }
  }

  // Only committed same-document fragment changes in the dedicated UI
  // WebContents can issue commands. Tab navigations never reach this observer.
  void DidFinishNavigation(content::NavigationHandle* handle) override {
    if (handle->IsInPrimaryMainFrame() && !handle->IsSameDocument()) {
      if (!handle->HasCommitted() || handle->IsErrorPage()) {
        LOG(ERROR) << "Sefar UI load failed: " << handle->GetNetErrorCode();
        host_->platform_window()->SetTitle(u"Sefar Browser - Interface load failed");
      } else {
        LOG(INFO) << "Sefar UI navigation committed";
        UpdateStartupTitle();
      }
    }
    if (!handle->IsInPrimaryMainFrame() || !handle->HasCommitted() ||
        handle->IsErrorPage())
      return;
    const GURL& url = handle->GetURL();
    if (url.GetWithoutRef() != GURL(kInterface)) {
      OnHostCloseRequested(host_.get());
      return;
    }
    if (!handle->IsSameDocument() || url.ref().size() > 32768)
      return;
    auto data = base::JSONReader::ReadDict(
        base::UnescapeBinaryURLComponent(url.ref()), base::JSON_PARSE_RFC);
    if (data)
      browser_->BrowserMainThread()->PostTask(
          FROM_HERE, base::BindOnce(&Browser::Command, weak_.GetWeakPtr(),
                                    std::move(*data)));
  }

  void PrimaryMainFrameRenderProcessGone(base::TerminationStatus status) override {
    LOG(ERROR) << "Sefar UI renderer exited: status=" << int(status)
               << " code=" << chrome_->GetCrashedErrorCode();
    startup_.Stop();
    if (ui_restarts_++ >= 2) {
      host_->platform_window()->SetTitle(u"Sefar Browser - Renderer stopped");
      return;
    }
    host_->platform_window()->SetTitle(u"Sefar Browser - Restoring toolbar");
    // Never destroy an observed WebContents inside its exit notification.
    browser_->BrowserMainThread()->PostTask(
        FROM_HERE, base::BindOnce(&Browser::LoadInterface, weak_.GetWeakPtr()));
  }
  void DidFirstVisuallyNonEmptyPaint() override {
    painted_ = true;
    UpdateStartupTitle();
    LOG(INFO) << "Sefar UI first paint";
  }

  // The toolbar's surface covers the page: a menu, a panel or a question.
  // Where the page begins.
  int Top() const { return full_ ? 0 : toolbar_; }
  bool Covered() const {
    if (overlay_ || menu_ || picker_)
      return true;
    auto it = tabs_.find(active_);
    return it != tabs_.end() && it->second && it->second->question();
  }
  void Later(void (Browser::*what)()) {
    browser_->BrowserMainThread()->PostTask(
        FROM_HERE, base::BindOnce(what, weak_.GetWeakPtr()));
  }
  int IdOf(const Tab* tab) const {
    for (auto& [id, item] : tabs_) {
      if (item.get() == tab)
        return id;
    }
    return 0;
  }

  // TabHost: called inside Chromium's own notifications, so anything that
  // moves the focus or destroys a tab waits for the next task.
  void TabChanged(Tab* tab) override {
    if (IdOf(tab) == active_ && Covered() != covered_)
      Later(&Browser::Update);
    Publish();
  }
  void TabVisited(Tab* tab) override {
    store_.Visit(tab->web_contents()->GetLastCommittedURL(),
                 base::UTF16ToUTF8(tab->web_contents()->GetTitle()));
  }
  void TabTitled(Tab* tab) override {
    store_.SetTitle(tab->web_contents()->GetLastCommittedURL(),
                    base::UTF16ToUTF8(tab->web_contents()->GetTitle()));
  }
  void TabExited() override { Later(&Browser::Update); }
  bool TabShown(const Tab* tab) const override {
    return IdOf(tab) == active_ && !overlay_;
  }
  bool TabRoom() const override { return tabs_.size() < kMaxTabs; }
  WebContents* TabOpens(std::unique_ptr<WebContents> contents,
                        bool in_front) override {
    auto* made = contents.get();
    const int id = next_id_++;
    tabs_.emplace(id, Adopt(std::move(contents)));
    if (in_front)
      active_ = id;
    Later(&Browser::Update);
    return made;
  }
  void TabMenu(Tab* tab) override {
    const int id = IdOf(tab);
    if (id != active_ || Covered()) {
      tab->CloseMenu();
      return;
    }
    menu_ = id;
    Later(&Browser::Update);
  }
  void TabFound(Tab* tab, int count, int current) override {
    if (IdOf(tab) != active_)
      return;
    base::DictValue found;
    found.Set("count", count);
    found.Set("current", current);
    Send("sefar-found:", found);
  }
  void TabZooms(Tab* tab, int step) override {
    static constexpr double kFactors[] = {.25, .33, .5,  .67, .75, .8,  .9, 1,
                                          1.1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4, 5};
    auto* page = tab->web_contents();
    double factor = 1;
    if (step) {
      const double now = blink::ZoomLevelToZoomFactor(
          content::HostZoomMap::GetZoomLevel(page));
      factor = now;
      if (step > 0) {
        for (double next : kFactors) {
          if (next > now + .01) {
            factor = next;
            break;
          }
        }
      } else {
        for (double next : kFactors) {
          if (next < now - .01)
            factor = next;
        }
      }
    }
    content::HostZoomMap::SetZoomLevel(
        page, factor == 1 ? 0 : blink::ZoomFactorToZoomLevel(factor));
    Publish();
  }
  void TabCloses(Tab* tab) override {
    browser_->BrowserMainThread()->PostTask(
        FROM_HERE, base::BindOnce(&Browser::Remove, weak_.GetWeakPtr(), IdOf(tab)));
  }
  void TabMayClose(Tab* tab, bool yes) override {
    const int id = IdOf(tab);
    if (!quitting_) {
      if (yes)
        TabCloses(tab);
      return;
    }
    if (yes) {
      agreed_.insert(id);
      Later(&Browser::AskToQuit);
    } else {
      quitting_ = false;
      agreed_.clear();
    }
  }
  void ZoomChanged(const content::HostZoomMap::ZoomLevelChange& change) {
    if (change.mode == content::HostZoomMap::ZOOM_CHANGED_FOR_HOST)
      store_.SetZoom(change.host, change.zoom_level);
    Publish();
  }

  std::unique_ptr<Tab> Adopt(std::unique_ptr<WebContents> contents) {
    ApplyScheme(contents.get());
    auto* view = contents->GetNativeView();
    // The contents a page opened are already in the window.
    if (view->parent() != host_->window())
      host_->window()->AddChild(view);
    // A tab opened behind the current one still needs a size to lay out in.
    const auto size = host_->window()->bounds().size();
    view->SetBounds(gfx::Rect(0, Top(), size.width(),
                              std::max(0, size.height() - Top())));
    return std::make_unique<Tab>(this, std::move(contents));
  }
  void NewTab() {
    if (tabs_.size() < kMaxTabs) {
      active_ = next_id_++;
      tabs_.emplace(active_, nullptr);
      Update();
    }
  }
  void Remove(int id) {
    auto tab = tabs_.find(id);
    if (tab == tabs_.end())
      return;
    if (menu_ == id)
      menu_ = 0;
    if (picking_ == id)
      picker_.reset();
    if (full_ == id)
      FillScreen(0);
    agreed_.erase(id);
    const bool selected = tab->first == active_;
    auto next = tabs_.erase(tab);
    if (tabs_.empty()) {
      NewTab();
      return;
    }
    if (selected)
      active_ = next == tabs_.end() ? tabs_.rbegin()->first : next->first;
    Update();
  }
  // An address from the toolbar, or an invalid one.
  static GURL Address(const std::string* text) {
    if (!text)
      return GURL();
    // The diagnostic maps to one bundled document only. Do not allow
    // arbitrary file navigation or share the toolbar browser context.
    if (*text == kGpuAddress)
      return GURL(kGpuPage);
    GURL url(*text);
    if (!url.is_valid() || !url.SchemeIsHTTPOrHTTPS() || url.has_username() ||
        url.has_password())
      return GURL();
    return url;
  }
  void Go(std::unique_ptr<Tab>& tab, const GURL& url) {
    // Pages of the web never share the PDF page's context.
    if (tab && tab->pdf())
      tab.reset();
    if (!tab)
      tab = Adopt(WebContents::Create(WebContents::CreateParams(context_)));
    tab->web_contents()->GetController().LoadURLWithParams(
        NavigationController::LoadURLParams(url));
  }
  void Copy(const std::u16string& text) {
    ui::ScopedClipboardWriter(ui::ClipboardBuffer::kCopyPaste).WriteText(text);
  }

  // A choice in the menu of a page. The list the toolbar showed came from
  // MenuItems(); the page's addresses never come back from the toolbar.
  void MenuCommand(const std::string& what) {
    const int id = std::exchange(menu_, 0);
    auto it = tabs_.find(id);
    if (it == tabs_.end() || !it->second || !it->second->menu()) {
      Update();
      return;
    }
    Tab* tab = it->second.get();
    const content::ContextMenuParams params = *tab->menu();
    auto* frame = tab->menu_frame();
    auto* page = tab->web_contents();
    tab->CloseMenu();
    Update();
    auto& controller = page->GetController();
    if (what == "openLink" || what == "openImage") {
      const GURL& url = what == "openLink" ? params.link_url : params.src_url;
      if (Tab::IsOpenable(url) && TabRoom()) {
        content::OpenURLParams open(
            url, content::Referrer(params.page_url, params.referrer_policy),
            WindowOpenDisposition::kNewBackgroundTab, ui::PAGE_TRANSITION_LINK,
            false);
        auto contents = WebContents::Create(WebContents::CreateParams(context_));
        contents->GetController().LoadURLWithParams(
            NavigationController::LoadURLParams(open));
        TabOpens(std::move(contents), false);
      }
    } else if (what == "copyLink") {
      Copy(base::UTF8ToUTF16(params.unfiltered_link_url.spec()));
    } else if (what == "copyImageLink") {
      Copy(base::UTF8ToUTF16(params.src_url.spec()));
    } else if ((what == "saveLink" || what == "saveImage") && frame) {
      const GURL& url = what == "saveLink" ? params.link_url : params.src_url;
      if (Tab::IsOpenable(url))
        page->SaveFrame(url,
                        content::Referrer(params.page_url, params.referrer_policy),
                        frame);
    } else if (what == "copyImage" && frame) {
      frame->CopyImageAt(params.x, params.y);
    } else if (what == "back" && controller.CanGoBack()) {
      controller.GoBack();
    } else if (what == "forward" && controller.CanGoForward()) {
      controller.GoForward();
    } else if (what == "reload") {
      controller.Reload(content::ReloadType::NORMAL, true);
    } else if (what == "print") {
      Print(page);
    } else if (what == "undo") {
      page->Undo();
    } else if (what == "redo") {
      page->Redo();
    } else if (what == "cut") {
      page->Cut();
    } else if (what == "copy") {
      page->Copy();
    } else if (what == "paste") {
      page->Paste();
    } else if (what == "selectAll") {
      page->SelectAll();
    }
  }
  static base::DictValue MenuItems(const Tab& tab) {
    const auto& at = *tab.menu();
    base::ListValue items;
    auto add = [&](const char* name, bool on) {
      base::DictValue item;
      item.Set("name", name);
      item.Set("on", on);
      items.Append(std::move(item));
    };
    using Flags = blink::ContextMenuDataEditFlags;
    const bool image =
        at.media_type == blink::mojom::ContextMenuDataMediaType::kImage;
    if (!at.link_url.is_empty()) {
      add("openLink", Tab::IsOpenable(at.link_url));
      add("saveLink", Tab::IsOpenable(at.link_url));
      add("copyLink", true);
    }
    if (image) {
      add("openImage", Tab::IsOpenable(at.src_url));
      add("saveImage", Tab::IsOpenable(at.src_url));
      add("copyImage", at.has_image_contents);
      add("copyImageLink", Tab::IsOpenable(at.src_url));
    }
    if (at.is_editable) {
      add("undo", at.edit_flags & Flags::kCanUndo);
      add("redo", at.edit_flags & Flags::kCanRedo);
      add("cut", at.edit_flags & Flags::kCanCut);
      add("copy", at.edit_flags & Flags::kCanCopy);
      add("paste", at.edit_flags & Flags::kCanPaste);
      add("selectAll", at.edit_flags & Flags::kCanSelectAll);
    } else if (!at.selection_text.empty()) {
      add("copy", at.edit_flags & Flags::kCanCopy);
      add("search", true);
    } else if (at.link_url.is_empty() && !image) {
      auto& controller = tab.web_contents()->GetController();
      add("back", controller.CanGoBack());
      add("forward", controller.CanGoForward());
      add("reload", true);
      add("print", true);
      add("selectAll", true);
    }
    base::DictValue menu;
    menu.Set("x", at.x);
    menu.Set("y", at.y);
    menu.Set("text", base::UTF16ToUTF8(at.selection_text.substr(0, 500)));
    menu.Set("items", std::move(items));
    return menu;
  }

  void Command(base::DictValue data) {
    const auto* command = data.FindString("action");
    if (!command || chrome_->GetLastCommittedURL().GetWithoutRef() != GURL(kInterface))
      return;
    const std::string& action = *command;
    VLOG(1) << "Sefar command " << action;
    auto& current = tabs_.at(active_);
    if (action == "close") {
      drop_downloads_ = data.FindBool("anyway").value_or(false);
      AskToQuit();
      return;
    } else if (action == "minimize") {
      host_->platform_window()->Minimize();
      return;
    } else if (action == "maximize") {
      auto* window = host_->platform_window();
      if (window->GetPlatformWindowState() == ui::PlatformWindowState::kMaximized)
        window->Restore();
      else
        window->Maximize();
      return;
    } else if (action == "overlay") {
      overlay_ = data.FindBool("open").value_or(false);
      Update();
      return;
    } else if (action == "print") {
      if (current && !current->stopped())
        Print(current->web_contents());
      return;
    } else if (action == "load") {
      if (const auto* what = data.FindString("what"))
        downloads_.Command(data.FindInt("id").value_or(0), *what);
      return;
    } else if (action.starts_with("pick")) {
      Pick(action, data);
      return;
    } else if (action == "keys") {
      FocusContents(chrome_.get());
      return;
    } else if (action == "settled") {
      // The box over the page is gone from the toolbar's picture.
      tall_ = Covered();
      Layout();
      return;
    } else if (action == "toolbar") {
      toolbar_ready_ = true;
      UpdateStartupTitle();
      toolbar_ = std::clamp(data.FindInt("height").value_or(116), 48, 300);
      Layout();
      return;
    } else if (action == "menu") {
      const auto* name = data.FindString("name");
      MenuCommand(name ? *name : std::string());
      return;
    } else if (action == "answer") {
      const auto* text = data.FindString("text");
      if (current && current->question() &&
          current->question()->id == data.FindInt("id"))
        current->Answer(data.FindBool("yes").value_or(false),
                        text ? base::UTF8ToUTF16(*text) : std::u16string(),
                        data.FindBool("mute").value_or(false));
      Later(&Browser::Update);
      return;
    } else if (action == "find") {
      const auto* text = data.FindString("text");
      if (current && text)
        current->Find(*text, !data.FindBool("back").value_or(false),
                      data.FindBool("again").value_or(false));
      return;
    } else if (action == "zoom") {
      if (current)
        TabZooms(current.get(), data.FindInt("step").value_or(0));
      return;
    } else if (action == "popup") {
      // The page's blocked window: opened now because the person asked.
      if (!current)
        return;
      const GURL url = current->blocked();
      current->ForgetBlocked();
      if (data.FindBool("open").value_or(false) && url.is_valid() && TabRoom()) {
        auto contents = WebContents::Create(WebContents::CreateParams(context_));
        contents->GetController().LoadURLWithParams(
            NavigationController::LoadURLParams(url));
        TabOpens(std::move(contents), true);
      }
      Publish();
      return;
    } else if (Saved(action, data) || Signs(action, data)) {
      return;
    }
    overlay_ = false;
    if (action == "newTab") {
      const GURL url = Address(data.FindString("url"));
      NewTab();
      if (url.is_valid())
        Go(tabs_.at(active_), url);
    } else if (action == "closeTab" || action == "selectTab") {
      auto tab = tabs_.find(data.FindInt("id").value_or(active_));
      if (tab == tabs_.end())
        return;
      if (action == "closeTab" && tab->second && !tab->second->stopped() &&
          tab->second->web_contents()->NeedToFireBeforeUnload()) {
        // Its page may ask to stay, in front.
        active_ = tab->first;
        Update();
        tabs_.at(active_)->web_contents()->DispatchBeforeUnload(false);
        return;
      }
      if (action == "closeTab") {
        Remove(tab->first);
        return;
      }
      active_ = tab->first;
    } else if (action == "home") {
      current.reset();
    } else if (action == "navigate") {
      const GURL url = Address(data.FindString("url"));
      if (!url.is_valid())
        return;
      Go(current, url);
    } else if (current) {
      auto& controller = current->web_contents()->GetController();
      if (action == "back" && controller.CanGoBack())
        controller.GoBack();
      else if (action == "forward" && controller.CanGoForward())
        controller.GoForward();
      else if (action == "reload")
        controller.Reload(content::ReloadType::NORMAL, true);
      else if (action == "stop")
        current->web_contents()->Stop();
    }
    Update();
  }

  // Saved passwords. The toolbar names a site and a person, and is told
  // names only. False: not one of these.
  bool Signs(const std::string& action, const base::DictValue& data) {
    auto& current = tabs_.at(active_);
    const auto* site = data.FindString("site");
    const auto* name = data.FindString("name");
    if (action == "login") {
      const auto* what = data.FindString("what");
      auto offer = current ? current->TakeOffer() : std::nullopt;
      if (offer && what && *what == "save")
        passwords_.Save(*offer);
      else if (offer && what && *what == "never")
        passwords_.SetNever(offer->site, true);
      Publish();
    } else if (action == "fill") {
      overlay_ = false;
      Update();
      const url::Origin here = current ? current->login_site() : url::Origin();
      std::optional<sefar_browser::Login> login;
      if (site && name && !here.opaque() && here.Serialize() == *site)
        login = passwords_.Find(here, *name);
      if (!login) {
        Filled(base::Value(false));
        return true;
      }
      current->web_contents()->GetPrimaryMainFrame()->ExecuteJavaScriptInIsolatedWorld(
          base::UTF8ToUTF16(sefar_browser::Passwords::FillScript(*login)),
          base::BindOnce(&Browser::Filled, weak_.GetWeakPtr()), kPasswordWorld);
    } else if (action == "logins" || action == "forgetLogin" ||
               action == "allowLogins") {
      if (action == "forgetLogin" && site && name)
        passwords_.Forget(*site, *name);
      if (action == "allowLogins" && site)
        passwords_.SetNever(url::Origin::Create(GURL(*site)), false);
      base::DictValue out = passwords_.ForToolbar();
      const url::Origin here = current ? current->login_site() : url::Origin();
      out.Set("here", here.opaque() ? std::string() : here.Serialize());
      Send("sefar-logins:", out);
      Publish();
    } else {
      return false;
    }
    return true;
  }
  void Filled(base::Value done) {
    base::DictValue out;
    out.Set("done", done.is_bool() && done.GetBool());
    Send("sefar-filled:", out);
  }
  const sefar_browser::Passwords& SavedLogins() const override {
    return passwords_;
  }

  // What is kept between sessions. False: not one of these.
  bool Saved(const std::string& action, const base::DictValue& data) {
    const auto* list = data.FindString("list");
    const auto* name = data.FindString("name");
    const auto* url = data.FindString("url");
    if (action == "save") {
      if (list && name && url)
        store_.Add(*list, *name, GURL(*url));
    } else if (action == "unsave") {
      if (list && url)
        store_.Remove(*list, *url);
    } else if (action == "engine") {
      if (name)
        store_.SetEngine(*name);
    } else if (action == "history") {
      const auto* query = data.FindString("query");
      constexpr size_t kLines = 100;
      const int skip = std::max(0, data.FindInt("skip").value_or(0));
      auto pages = store_.Find(query ? *query : std::string(),
                               data.FindDouble("from").value_or(0),
                               data.FindDouble("to").value_or(1e18), skip,
                               kLines + 1);
      base::DictValue out;
      const bool more = pages.size() > kLines;
      if (more)
        pages.erase(pages.end() - 1);
      out.Set("more", more);
      out.Set("skip", skip);
      out.Set("asked", data.FindInt("asked").value_or(0));
      out.Set("pages", std::move(pages));
      Send("sefar-history:", out);
      return true;
    } else if (action == "resetSite") {
      if (url && name)
        store_.ForgetSite(*url, *name);
    } else if (action == "forget") {
      if (const auto* urls = data.FindList("urls")) {
        for (const auto& page : *urls) {
          if (page.is_string())
            store_.Forget(page.GetString());
        }
      }
      return true;
    } else if (action == "clear") {
      using Remover = content::BrowsingDataRemover;
      if (data.FindBool("history").value_or(false))
        store_.ForgetAll();
      Remover::DataType kinds = 0;
      if (data.FindBool("sites").value_or(false))
        kinds |= Remover::DATA_TYPE_COOKIES | Remover::DATA_TYPE_DOM_STORAGE;
      if (data.FindBool("cache").value_or(false))
        kinds |= Remover::DATA_TYPE_CACHE;
      if (kinds)
        context_->GetBrowsingDataRemover()->Remove(
            base::Time(), base::Time::Max(), kinds,
            Remover::ORIGIN_TYPE_UNPROTECTED_WEB);
      return true;
    } else {
      return false;
    }
    PublishData();
    return true;
  }

  void Layout() {
    if (!chrome_)
      return;
    auto bounds = host_->window()->bounds().size();
    // Keep the editable toolbar in a separate, fully visible surface.
    // Rendering the entire start page underneath a tab wastes CPU and
    // can leave its frame throttled when page content has focus.
    const bool page_visible = active_ && tabs_.contains(active_) &&
                              tabs_.at(active_) && !tabs_.at(active_)->stopped();
    chrome_->GetNativeView()->SetBounds(gfx::Rect(
        // Out of sight, still alive, while a page fills the screen.
        0, page_visible && full_ && !Covered() && !tall_ ? -toolbar_ : 0,
        bounds.width(),
        page_visible && !Covered() && !tall_
            ? std::min(toolbar_, bounds.height())
            : bounds.height()));
    // Hidden tabs retain their previous viewport. Update() calls Layout
    // before showing a tab, so only the visible renderer needs resize IPC.
    if (page_visible) {
      auto* view = tabs_.at(active_)->web_contents()->GetNativeView();
      const gfx::Rect page(0, Top(), bounds.width(),
                           std::max(0, bounds.height() - Top()));
      if (view->bounds() != page)
        view->SetBounds(page);
    }
  }

  void Update() {
    if (full_ && full_ != active_)
      LeaveFull();
    if (picker_ && picking_ != active_)
      picker_.reset();
    tall_ |= Covered();
    Layout();
    WebContents* focus = chrome_.get();
    for (auto& [id, tab] : tabs_) {
      if (!tab)
        continue;
      auto* contents = tab->web_contents();
      auto* view = contents->GetNativeView();
      if (id == active_ && !tab->stopped()) {
        host_->window()->StackChildAtTop(view);
        view->Show();
        contents->WasShown();
        if (!Covered())
          focus = contents;
      } else {
        view->Hide();
        contents->WasHidden();
      }
    }
    // The toolbar grows over the page for a menu or a question.
    host_->window()->StackChildAtTop(chrome_->GetNativeView());
    const bool address =
        !Covered() && !address_asked_.is_null() &&
        base::TimeTicks::Now() - address_asked_ < base::Seconds(2);
    if (!Covered())
      address_asked_ = base::TimeTicks();
    FocusContents(address ? chrome_.get() : focus);
    Publish(address);
  }

  // The whole screen. The desktop hides its bars and tells how to leave.
  void TabFills(Tab* tab, bool on) override {
    const int id = IdOf(tab);
    if (on && id && id == active_)
      FillScreen(id);
    else if (!on && id == full_)
      FillScreen(0);
  }
  bool TabFull(const Tab* tab) const override {
    return full_ && IdOf(tab) == full_;
  }
  void FillScreen(int id) {
    if (full_ == id)
      return;
    full_ = id;
    host_->platform_window()->SetFullscreen(id != 0, display::kInvalidDisplayId);
    Layout();
    Publish();
  }
  void LeaveFull() {
    if (auto it = tabs_.find(full_); full_ && it != tabs_.end() && it->second)
      it->second->web_contents()->ExitFullscreen(true);
  }
  // The desktop gave it, or took it back.
  void FullChanged(bool on) {
    if (!on)
      LeaveFull();
  }

  // Files for a page.
  void TabPicks(Tab* tab,
                scoped_refptr<content::FileSelectListener> listener,
                const blink::mojom::FileChooserParams& params) override {
    if (!TabShown(tab) || Covered() ||
        !sefar_browser::Picker::Can(params.mode)) {
      listener->FileSelectionCanceled();
      return;
    }
    LeaveFull();
    picking_ = active_;
    picker_ = std::make_unique<sefar_browser::Picker>(
        home_, std::move(listener), params,
        base::BindRepeating(&Browser::Listed, weak_.GetWeakPtr()));
    Update();
  }
  void Listed(const base::DictValue& files) { Send("sefar-files:", files); }
  void Pick(const std::string& action, const base::DictValue& data) {
    if (!picker_)
      return;
    const auto* name = data.FindString("name");
    if (action == "pickPlace" && name) {
      picker_->Place(*name);
    } else if (action == "pickEnter" && name) {
      picker_->Enter(*name);
    } else if (action == "pickUp") {
      picker_->Up();
    } else if (action == "pickAll") {
      picker_->All(data.FindBool("all").value_or(false));
    } else if (action == "pickDone" || action == "pickCancel") {
      auto picker = std::move(picker_);
      if (action == "pickDone")
        picker->Choose(data.FindList("names"));
      picker.reset();
      Update();
    }
  }

  void ReadPdf(WebContents* from,
               const GURL& url,
               const std::string& name,
               const base::FilePath& path) {
    base::ThreadPool::PostTaskAndReplyWithResult(
        FROM_HERE, {base::MayBlock(), base::TaskPriority::USER_BLOCKING},
        base::BindOnce(
            [](const base::FilePath& path) {
              std::string bytes;
              const bool ok =
                  base::ReadFileToStringWithMaxSize(path, &bytes, 512 << 20);
              base::DeleteFile(path);
              return ok ? base::MakeRefCounted<base::RefCountedString>(
                              std::move(bytes))
                        : nullptr;
            },
            path),
        base::BindOnce(&Browser::ShowPdf, weak_.GetWeakPtr(),
                       from ? from->GetWeakPtr() : nullptr, url, name));
  }
  void ShowPdf(base::WeakPtr<WebContents> from,
               const GURL& url,
               const std::string& name,
               scoped_refptr<base::RefCountedString> file) {
    if (!file || !TabRoom()) {
      PdfSaved(std::string());
      return;
    }
    // A tab opened only for the file has nothing else to show.
    int empty = 0;
    for (auto& [id, tab] : tabs_) {
      if (tab && from && tab->web_contents() == from.get() &&
          (!from->GetController().GetLastCommittedEntry() ||
           from->GetController().GetLastCommittedEntry()->IsInitialEntry()))
        empty = id;
    }
    auto tab = Adopt(WebContents::Create(WebContents::CreateParams(local_)));
    auto* page = tab->web_contents();
    tab->SetPdf(std::make_unique<sefar_browser::PdfView>(
        page, url, name, file,
        base::BindRepeating(&Browser::PdfTells, weak_.GetWeakPtr(),
                            page->GetWeakPtr()),
        base::BindRepeating(&Browser::PdfFound, weak_.GetWeakPtr(),
                            page->GetWeakPtr())));
    active_ = empty ? empty : next_id_++;
    tabs_[active_] = std::move(tab);
    page->GetController().LoadURLWithParams(NavigationController::LoadURLParams(
        GURL(sefar_browser::PdfView::kPage)));
    Update();
  }
  Tab* TabOf(WebContents* page) {
    for (auto& [id, tab] : tabs_) {
      if (page && tab && tab->web_contents() == page)
        return tab.get();
    }
    return nullptr;
  }
  void PdfTells(base::WeakPtr<WebContents> page,
                const std::string& what,
                const std::string& text) {
    Tab* tab = TabOf(page.get());
    if (!tab || !tab->pdf())
      return;
    if (what == "copy")
      Copy(base::UTF8ToUTF16(text));
    else if (what == "save")
      SavePdf(tab);
  }
  void PdfFound(base::WeakPtr<WebContents> page, int count, int current) {
    if (Tab* tab = TabOf(page.get()))
      TabFound(tab, count, current);
  }
  void SavePdf(Tab* tab) {
    downloads_.Save(tab->pdf()->url(), tab->pdf()->name(), "application/pdf",
                    tab->pdf()->file(),
                    base::BindOnce(&Browser::PdfSaved, weak_.GetWeakPtr()));
  }

  // Printing is saving a PDF: the system has no printers yet.
  void Print(WebContents* page) {
    if (Tab* tab = TabOf(page); tab && tab->pdf()) {
      SavePdf(tab);
      return;
    }
    auto params = print_to_pdf::GetPrintPagesParams(
        page->GetLastCommittedURL(), /*landscape=*/false,
        /*display_header_footer=*/false, /*print_background=*/true,
        /*scale=*/1.0, /*paper_width=*/8.27, /*paper_height=*/11.69,
        /*margin_top=*/.4, /*margin_bottom=*/.4, /*margin_left=*/.4,
        /*margin_right=*/.4, /*header_template=*/std::nullopt,
        /*footer_template=*/std::nullopt, /*prefer_css_page_size=*/true,
        /*generate_tagged_pdf=*/false, /*generate_document_outline=*/false);
    auto* ready = std::get_if<printing::mojom::PrintPagesParamsPtr>(&params);
    auto* manager = HeadlessPrintManager::FromWebContents(page);
    if (!ready || !manager) {
      PdfSaved(std::string());
      return;
    }
    const std::string title = base::UTF16ToUTF8(page->GetTitle());
    manager->PrintToPdf(
        page->GetPrimaryMainFrame(), std::string(), std::move(*ready),
        base::BindOnce(&Browser::Printed, weak_.GetWeakPtr(),
                       page->GetLastCommittedURL(),
                       (title.empty() ? "page" : title) + ".pdf"));
  }
  void Printed(const GURL& url,
               const std::string& name,
               print_to_pdf::PdfPrintResult result,
               scoped_refptr<base::RefCountedMemory> bytes) {
    LOG(INFO) << "Sefar page as PDF result=" << int(result)
              << " bytes=" << (bytes ? bytes->size() : 0);
    if (result != print_to_pdf::PdfPrintResult::kPrintSuccess || !bytes) {
      PdfSaved(std::string());
      return;
    }
    downloads_.Save(url, name, "application/pdf", std::move(bytes),
                    base::BindOnce(&Browser::PdfSaved, weak_.GetWeakPtr()));
  }
  void PdfSaved(const std::string& name) {
    base::DictValue data;
    data.Set("name", name);
    Send("sefar-saved:", data);
  }
  // window.print(): never without asking.
  void PageWantsPrint(WebContents* page) {
    for (auto& [id, tab] : tabs_) {
      if (!tab || tab->web_contents() != page)
        continue;
      tab->AskSite("print", page->GetPrimaryMainFrame()->GetLastCommittedOrigin(),
                   base::BindOnce(&Browser::PrintAnswered, weak_.GetWeakPtr(),
                                  page->GetWeakPtr()));
      return;
    }
  }
  void PrintAnswered(base::WeakPtr<WebContents> page, bool yes, bool) {
    // After the page's own print call has returned.
    if (yes && page)
      browser_->BrowserMainThread()->PostTask(
          FROM_HERE, base::BindOnce(&Browser::PrintLater, weak_.GetWeakPtr(), page));
  }
  void PrintLater(base::WeakPtr<WebContents> page) {
    if (page)
      Print(page.get());
  }

  void PublishDownloads() {
    base::DictValue data;
    data.Set("items", downloads_.List());
    Send("sefar-loads:", data);
  }
  // One file by itself; the person is asked about the ones after it.
  void MayDownload(WebContents* page, base::OnceCallback<void(bool)> done) {
    for (auto& [id, tab] : tabs_) {
      if (!tab || tab->web_contents() != page)
        continue;
      tab->CountDownload();
      if (tab->downloads() > 1)
        AskSite(page->GetPrimaryMainFrame(), "downloads", std::move(done));
      else
        std::move(done).Run(true);
      return;
    }
    std::move(done).Run(true);  // A tab opened only for the file.
  }
  void AskSite(content::RenderFrameHost* frame,
               const std::string& kind,
               base::OnceCallback<void(bool)> done) {
    const url::Origin site = frame->GetLastCommittedOrigin();
    if (auto saved = store_.Site(site, kind)) {
      std::move(done).Run(*saved);
      return;
    }
    auto* page = WebContents::FromRenderFrameHost(frame);
    for (auto& [id, tab] : tabs_) {
      if (!tab || tab->web_contents() != page)
        continue;
      tab->AskSite(kind, site,
                   base::BindOnce(&Browser::SiteAnswered, weak_.GetWeakPtr(),
                                  site, kind, std::move(done)));
      return;
    }
    std::move(done).Run(false);
  }
  // First the person's answer for this site, then the system's own question
  // for the whole browser (once, until it is closed).
  void TabListens(content::RenderFrameHost* frame,
                  base::OnceCallback<void(bool)> done) override {
    const std::string why =
        "For the site " + frame->GetLastCommittedOrigin().Serialize();
    AskSite(frame, "microphone",
            base::BindOnce(
                [](std::string why, base::OnceCallback<void(bool)> done,
                   bool yes) {
                  if (!yes) {
                    std::move(done).Run(false);
                    return;
                  }
                  base::ThreadPool::PostTaskAndReplyWithResult(
                      FROM_HERE,
                      {base::MayBlock(),
                       base::TaskShutdownBehavior::CONTINUE_ON_SHUTDOWN},
                      base::BindOnce(
                          [](std::string why) {
                            return syscall(89, 0L, why.data(), why.size()) == 1;
                          },
                          std::move(why)),
                      std::move(done));
                },
                why, std::move(done)));
  }
  bool SiteMayListen(const url::Origin& site) override {
    return store_.Site(site, "microphone").value_or(false);
  }
  void SiteAnswered(const url::Origin& site,
                    const std::string& kind,
                    base::OnceCallback<void(bool)> done,
                    bool yes,
                    bool keep) {
    if (keep) {
      store_.SetSite(site, kind, yes);
      PublishData();
    }
    std::move(done).Run(yes);
  }

  void ApplyScheme(WebContents* contents) {
    auto prefs = contents->GetOrCreateWebPreferences();
    auto scheme = light_ ? blink::mojom::PreferredColorScheme::kLight
                         : blink::mojom::PreferredColorScheme::kDark;
    if (prefs.preferred_color_scheme == scheme &&
        prefs.preferred_root_scrollbar_color_scheme == scheme)
      return;
    prefs.preferred_color_scheme = scheme;
    prefs.preferred_root_scrollbar_color_scheme = scheme;
    contents->SetWebPreferences(prefs);
  }

  void AppearanceChanged(bool light, int accent) {
    if (light_ == light && accent_ == accent)
      return;
    light_ = light;
    accent_ = accent;
    if (chrome_)
      ApplyScheme(chrome_.get());
    for (auto& entry : tabs_) {
      if (entry.second)
        ApplyScheme(entry.second->web_contents());
    }
    Publish();
  }

  bool InterfaceReady() const {
    return chrome_ && chrome_->GetPrimaryMainFrame()->IsRenderFrameLive() &&
           chrome_->GetLastCommittedURL().GetWithoutRef() == GURL(kInterface);
  }
  // The local file has an opaque Blink origin. Address the verified
  // UI page directly. External tabs use separate WebContents.
  void Post(const std::string& text) {
    content::MessagePortProvider::PostMessageToFrame(
        chrome_->GetPrimaryPage(), nullptr, nullptr, base::UTF8ToUTF16(text));
  }
  void Send(const char* kind, const base::DictValue& data) {
    if (auto json = base::WriteJson(data); json && InterfaceReady())
      Post(kind + *json);
  }
  // A key pressed in the page for something the toolbar does.
  void Tell(const char* what) {
    base::DictValue data;
    data.Set("act", what);
    Send("sefar-act:", data);
  }
  void PublishData() {
    auto json = base::WriteJson(store_.ForToolbar());
    if (!json || !InterfaceReady() || *json == last_data_)
      return;
    last_data_ = *json;
    Post("sefar-data:" + *json);
  }

  void Publish(bool select_address = false) {
    if (!InterfaceReady())
      return;
    base::ListValue list;
    for (auto& [id, tab] : tabs_) {
      auto* page = tab ? tab->web_contents() : nullptr;
      base::DictValue item;
      item.Set("id", id);
      item.Set("title", page ? base::UTF16ToUTF8(page->GetTitle()) : "New Tab");
      const auto url = page && tab->pdf() ? tab->pdf()->url().spec()
                       : page             ? page->GetVisibleURL().spec()
                                          : std::string();
      item.Set("url", url == kGpuPage ? kGpuAddress : url);
      item.Set("stopped", tab && tab->stopped());
      item.Set("listens", tab && tab->listening());
      item.Set("loading", page && !tab->stopped() && page->IsLoading());
      item.Set("canGoBack", page && page->GetController().CanGoBack());
      item.Set("canGoForward", page && page->GetController().CanGoForward());
      list.Append(std::move(item));
    }
    base::DictValue state;
    state.Set("selectAddress", select_address);
    state.Set("activeId", active_);
    state.Set("light", light_);
    state.Set("accent", accent_);
    state.Set("tabs", std::move(list));
    covered_ = Covered();
    state.Set("full", full_ != 0);
    state.Set("pick", picker_ != nullptr);
    if (auto it = tabs_.find(active_); it != tabs_.end() && it->second) {
      const Tab& tab = *it->second;
      state.Set("page", !tab.stopped());
      state.Set("zoom", static_cast<int>(
          blink::ZoomLevelToZoomFactor(
              content::HostZoomMap::GetZoomLevel(tab.web_contents())) * 100 + .5));
      if (menu_ == active_ && tab.menu())
        state.Set("menu", MenuItems(tab));
      if (tab.blocked().is_valid())
        state.Set("popup", tab.blocked().host());
      if (const url::Origin site = tab.login_site(); !site.opaque())
        state.Set("logins", static_cast<int>(passwords_.Names(site).size()));
      if (const auto* offer = tab.offer()) {
        base::DictValue login;
        login.Set("site", offer->site.Serialize());
        login.Set("name", offer->name);
        login.Set("update", passwords_.Find(offer->site, offer->name).has_value());
        state.Set("login", std::move(login));
      }
      if (const auto* question = tab.question()) {
        base::DictValue ask;
        ask.Set("id", question->id);
        ask.Set("kind", question->kind);
        ask.Set("site", question->site);
        ask.Set("text", base::UTF16ToUTF8(question->text));
        ask.Set("answer", base::UTF16ToUTF8(question->answer));
        ask.Set("repeated", question->repeated);
        state.Set("ask", std::move(ask));
      }
    }
    auto json = base::WriteJson(state);
    if (json && (select_address || *json != last_state_)) {
      if (!select_address)
        last_state_ = *json;
      Post("sefar-state:" + *json);
    }
  }

  bool covered_ = false;
  // When Ctrl+L came while a box covered the page.
  base::TimeTicks address_asked_;
  // The toolbar still covers the page, until its box is off the picture.
  bool tall_ = false;
  bool light_ = false;
  int accent_ = 0x3286e8;
  base::CallbackListSubscription appearance_;
  base::OneShotTimer startup_;
  int ui_restarts_ = 0;
  bool painted_ = false;
  bool toolbar_ready_ = false;
  bool retried_ = false;
  raw_ptr<HeadlessBrowserContextImpl> local_ = nullptr;
  raw_ptr<HeadlessBrowser> browser_ = nullptr;
  raw_ptr<HeadlessBrowserContextImpl> context_ = nullptr;
  HeadlessFocusClient focus_;
  std::unique_ptr<aura::WindowTreeHostPlatform> host_;
  std::unique_ptr<HeadlessWindowParentingClient> parent_;
  std::unique_ptr<aura::client::DefaultCaptureClient> capture_;
  std::unique_ptr<WebContents> chrome_;
  std::map<int, std::unique_ptr<Tab>> tabs_;
  base::FilePath profile_;
  base::FilePath home_;
  sefar_browser::Store store_;
  sefar_browser::Passwords passwords_;
  sefar_browser::Downloads downloads_;
  sefar_browser::Permissions permissions_;
  // Close although some are not finished.
  bool drop_downloads_ = false;
  std::unique_ptr<sefar_browser::Picker> picker_;
  int picking_ = 0;
  // The tab that fills the screen, 0: none.
  int full_ = 0;
  base::CallbackListSubscription full_changes_;
  base::CallbackListSubscription zoom_changes_;
  // The tab whose menu is open, 0: none.
  int menu_ = 0;
  // Asking every page before the window closes, and those that agreed.
  bool quitting_ = false;
  std::set<int> agreed_;
  std::string last_state_;
  std::string last_data_;
  int next_id_ = 1;
  int active_ = 0;
  int toolbar_ = 116;
  bool overlay_ = false;
  base::WeakPtrFactory<Browser> weak_{this};
};
}  // namespace

int HeadlessShellMain(content::ContentMainParams params) {
  base::CommandLine::Init(params.argc, params.argv);
  auto* command = base::CommandLine::ForCurrentProcess();
  // The Vulkan layer (crates/sefar-vk) looks for this in its own process.
  // Only images for trials have the file, and only the browser reads it.
  const bool worker =
      !command->GetSwitchValueASCII(::switches::kProcessType).empty();
  if (!worker && base::PathExists(base::FilePath("/etc/webgl-card")))
    command->AppendSwitch("sefar-webgl-card");
  if (command->HasSwitch("sefar-webgl-card"))
    setenv("SEFAR_WEBGL_CARD", "1", 1);
  if (worker) {
    HeadlessContentMainDelegate child(nullptr);
    params.delegate = &child;
    base::Process::TerminateCurrentProcessImmediately(content::ContentMain(std::move(params)));
  }
  // Before anything else runs or starts. Taken in every case, so that no
  // other process finds it.
  std::string key;
  if (command->HasSwitch("sefar-key-on-stdin")) {
    command->RemoveSwitch("sefar-key-on-stdin");
    key = sefar_browser::Passwords::TakeKey();
  }
  // Use the browser's network capability without granting network access
  // to renderer workers or loading a second copy of the network process.
  content::ForceInProcessNetworkService();
  command->AppendSwitch("sefar-desktop-browser");
  command->AppendSwitchASCII("ozone-platform", "sefar");
  command->AppendSwitch("disable-backgrounding-occluded-windows");
  // Let Chromium throttle hidden tabs. The local toolbar remains visible
  // and Update() marks only inactive page WebContents as hidden.
  // Only attempt native EGL on an explicit development launch. Shipping
  // images lack a native GLES provider. A hardware cursor is insufficient.
  const bool egl_test = command->HasSwitch("sefar-egl-test") &&
                        !command->HasSwitch("disable-gpu");
  const bool native_ready = egl_test && HasNativeEGLBindings();
  if (egl_test && !native_ready) {
    LOG(WARNING) << "Sefar EGL preflight failed, reverting to default backend";
    command->RemoveSwitch("use-gl");
    command->RemoveSwitch("use-angle");
    command->RemoveSwitch("enable-gpu");
  }
#if defined(SEFAR_WEBGL_PREVIEW)
  // This binary includes the offscreen Vulkan ANGLE backend and SwiftShader.
  // Keep Viz on the incremental raster surface for ordinary desktop content.
  const bool software_gl = !command->HasSwitch("disable-gpu") && !native_ready;
#else
  constexpr bool software_gl = false;
#endif
  if (software_gl) {
    LOG(INFO) << "Sefar WebGL preview: requesting ANGLE with software Vulkan";
    command->AppendSwitch("enable-gpu");
    command->AppendSwitchASCII("use-gl", "angle");
    command->AppendSwitchASCII("use-angle", "vulkan");
    command->AppendSwitch("disable-gpu-compositing");
    // Only images for trials have this file: the Vulkan device WebGL 1 pages
    // draw on (docs/webgl-card-plan.md, step D-1).
    std::string device;
    if (!command->HasSwitch("sefar-webgl-device") &&
        base::ReadFileToStringWithMaxSize(
            base::FilePath("/etc/webgl-device"), &device, 32)) {
      command->AppendSwitchASCII("sefar-webgl-device",
                                 device.substr(0, device.find('\n')));
    }
  } else if (native_ready) {
    command->AppendSwitch("enable-gpu");
    command->AppendSwitchASCII("use-gl", "egl");
  } else {
    command->AppendSwitch("disable-gpu");
  }
  // Images for trials say so here: what draws pages and windows is a process
  // of its own, without files, network or passwords
  // (docs/webgl-card-plan.md, step D-5).
  if (!base::PathExists(base::FilePath("/etc/draw-apart")))
    command->AppendSwitch("in-process-gpu");
  // No keyring to seal cookies with: the folder's owner and mode protect them.
  command->AppendSwitch("disable-cookie-encryption");
  // The desktop names the person's own folder. Without it, or while another
  // browser uses it, nothing is kept after the window closes.
  sefar_browser::ProfileLock lock;
  base::FilePath profile = command->GetSwitchValuePath("user-data-dir");
  if (!profile.empty() && (!profile.IsAbsolute() || profile.ReferencesParent() ||
                           !base::CreateDirectory(profile) || !lock.Take())) {
    LOG(ERROR) << "Sefar profile cannot be used, nothing will be saved";
    profile.clear();
  }
  LOG(INFO) << "Sefar profile kept=" << !profile.empty();
  // The profile is a folder in the person's own.
  const base::FilePath given = command->GetSwitchValuePath("user-data-dir");
  const base::FilePath home =
      given.IsAbsolute() && !given.ReferencesParent() ? given.DirName()
                                                      : base::GetHomeDir();
  Browser window;
  window.Load(profile, home, std::move(key));
  HeadlessContentMainDelegate delegate(std::make_unique<HeadlessBrowserImpl>(
      base::BindOnce(&Browser::Start, base::Unretained(&window))));
  params.delegate = &delegate;
  return content::ContentMain(std::move(params));
}
}  // namespace headless
