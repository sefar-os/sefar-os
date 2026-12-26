// Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
// SPDX-License-Identifier: MIT OR Apache-2.0

#ifndef SEFAR_PDF_PDF_PAGES_IMPL_H_
#define SEFAR_PDF_PDF_PAGES_IMPL_H_

#include <string>
#include <vector>

#include "components/services/sefar_pdf/pdf_pages.mojom.h"
#include "mojo/public/cpp/bindings/pending_receiver.h"
#include "mojo/public/cpp/bindings/receiver.h"
#include "third_party/pdfium/public/cpp/fpdf_scopers.h"

namespace sefar {
class PdfPagesImpl final : public mojom::PdfPages {
 public:
  explicit PdfPagesImpl(mojo::PendingReceiver<mojom::PdfPages> receiver);
  ~PdfPagesImpl() override;

  void Open(mojo_base::BigBuffer file,
            const std::string& password,
            OpenCallback done) override;
  void Draw(uint32_t page, uint32_t width, DrawCallback done) override;
  void Text(uint32_t page, TextCallback done) override;

 private:
  // The document reads from here as long as it is open.
  std::vector<uint8_t> file_;
  ScopedFPDFDocument document_;
  mojo::Receiver<mojom::PdfPages> receiver_;
};
}  // namespace sefar
#endif
