#include "content/common/font_list.h"

#include "base/values.h"
#include "skia/ext/font_utils.h"
#include "third_party/skia/include/core/SkFontMgr.h"
#include "third_party/skia/include/core/SkString.h"

namespace content {
base::ListValue GetFontList_SlowBlocking() {
  base::ListValue result;
  auto manager = skia::DefaultFontMgr();
  for (int i = 0; i < manager->countFamilies(); ++i) {
    SkString family;
    manager->getFamilyName(i, &family);
    base::ListValue item;
    item.Append(family.c_str());
    item.Append(family.c_str());
    result.Append(std::move(item));
  }
  return result;
}
}  // namespace content
