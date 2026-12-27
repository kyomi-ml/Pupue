# Distribution review for the 6.2.0 candidate

Review status: pending

Reviewed on 2026-12-27. Scope is the Windows distribution including its existing embedded AVR image. The source branch, private QA builds and the documentation site can be tested independently. The public download links still identify 6.0.0. No new stable tag should be created while this review is open.

## Evidence

- The [component inventory](https://github.com/kyomi-ml/Silune/blob/master/THIRD_PARTY_NOTICES.md#1-firmware-update-bundle) records GPL-3.0-or-later for this branch's board code. The Windows application ships a precompiled board image inside its resources. The Windows application and the AVR image are separate executables. The license question also exists within the AVR image.
- The [build recipe](https://github.com/kyomi-ml/Silune/blob/master/packaging/firmware_update.ini) pins USB Host Shield 2.0 to [e5bc995](https://github.com/felis/USB_Host_Shield_2.0/tree/e5bc9950ba5389b67ad99175c312154af53df71d). The [board source](https://github.com/kyomi-ml/Silune/blob/master/firmware/src/main.cpp#L72-L74) and [input parser header](https://github.com/kyomi-ml/Silune/blob/master/firmware/src/hidmouserptparser.h#L5) include the library's USB and HID headers.
- [Upstream changed selected files](https://github.com/felis/USB_Host_Shield_2.0/commit/00aa35518b618e75af5cee29297c1abfb0af969b) following [issue 364](https://github.com/felis/USB_Host_Shield_2.0/issues/364). At the pinned revision [Usb.h](https://github.com/felis/USB_Host_Shield_2.0/blob/e5bc9950ba5389b67ad99175c312154af53df71d/Usb.h#L1-L5) permits later versions. The headers in [hiduniversal.h](https://github.com/felis/USB_Host_Shield_2.0/blob/e5bc9950ba5389b67ad99175c312154af53df71d/hiduniversal.h#L1-L8), [usbhid.h](https://github.com/felis/USB_Host_Shield_2.0/blob/e5bc9950ba5389b67ad99175c312154af53df71d/usbhid.h#L1-L8) and [Usb.cpp](https://github.com/felis/USB_Host_Shield_2.0/blob/e5bc9950ba5389b67ad99175c312154af53df71d/Usb.cpp#L1-L8) specify version 2 without an explicit later-version option.
- [The maintainer described a selected list](https://github.com/felis/USB_Host_Shield_2.0/issues/364#issuecomment-380037390). The pinned [HID implementation](https://github.com/felis/USB_Host_Shield_2.0/blob/e5bc9950ba5389b67ad99175c312154af53df71d/hiduniversal.cpp#L1-L8) and [USB HID implementation](https://github.com/felis/USB_Host_Shield_2.0/blob/e5bc9950ba5389b67ad99175c312154af53df71d/usbhid.cpp#L1-L8) also identify GPL v2. The review found no later-version grant covering those files.
- The [GNU compatibility guide, page 4](https://www.gnu.org/licenses/quick-guide-gplv3.pdf#page=4) distinguishes these grants. The broader wording in one header does not establish a grant for every file. This record identifies an unresolved question about the bundled image. It is not a legal determination.

## Decision and next steps

Keep the existing source, firmware, USB identifiers, license text and device unchanged. Before approving a new bundled release, record a source-backed determination covering the exact image and all included HID sources, or obtain written permission for this combination from the relevant rights holders. Record the scope, references, reviewer and date in this document. Only then change the status and verify the release checklist. The publication workflow checks this file from the tagged commit before accessing signing secrets.

Neither changing the description of a license nor signing a binary resolves this question. A separate firmware-free distribution would change the product and is outside this review.
