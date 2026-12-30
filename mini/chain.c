// Starts another system's boot loader, on whichever disk it is, for the menu's entries: systemd-boot
// itself starts only files of its own partition. Its options are "PARTUUID \EFI\...\loader.efi".
#include <efi.h>
#include <efilib.h>

// A partition's UUID as its table has it. Compared as bytes: the library's own comparison of text takes
// capitals for others where a firmware has no collation protocol, as newer ones don't.
static BOOLEAN parse(const CHAR16 *text, UINT8 uuid[16]) {
  static const UINT8 place[16] = {3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15};
  UINTN n = 0;
  ZeroMem(uuid, 16);
  for (; *text; text++) {
    CHAR16 c = *text; UINT8 digit;
    if (c == L'-') continue;
    if (c >= L'0' && c <= L'9') digit = c - L'0';
    else if ((c | 0x20) >= L'a' && (c | 0x20) <= L'f') digit = (c | 0x20) - L'a' + 10;
    else return FALSE;
    if (n >= 32) return FALSE;
    uuid[place[n / 2]] = uuid[place[n / 2]] << 4 | digit; n++;
  }
  return n == 32;
}

static BOOLEAN is_partition(EFI_HANDLE handle, const UINT8 uuid[16]) {
  EFI_DEVICE_PATH *node = DevicePathFromHandle(handle);
  for (; node && !IsDevicePathEnd(node); node = NextDevicePathNode(node)) {
    if (DevicePathType(node) != MEDIA_DEVICE_PATH || DevicePathSubType(node) != MEDIA_HARDDRIVE_DP) continue;
    HARDDRIVE_DEVICE_PATH *hd = (HARDDRIVE_DEVICE_PATH *)node;
    return hd->SignatureType == SIGNATURE_TYPE_GUID && CompareMem(hd->Signature, uuid, 16) == 0;
  }
  return FALSE;
}

static EFI_HANDLE find(const UINT8 uuid[16]) {
  EFI_HANDLE *handles = NULL, found = NULL; UINTN n = 0;
  if (EFI_ERROR(LibLocateHandle(ByProtocol, &gEfiSimpleFileSystemProtocolGuid, NULL, &n, &handles))) return NULL;
  for (UINTN i = 0; i < n && !found; i++) if (is_partition(handles[i], uuid)) found = handles[i];
  FreePool(handles);
  return found;
}

// Firmware that starts fast has found only the disk it started from.
static void connect_all(void) {
  EFI_HANDLE *handles = NULL; UINTN n = 0;
  if (EFI_ERROR(LibLocateHandle(AllHandles, NULL, NULL, &n, &handles))) return;
  for (UINTN i = 0; i < n; i++) uefi_call_wrapper(BS->ConnectController, 4, handles[i], NULL, NULL, TRUE);
  FreePool(handles);
}

// systemd-boot tells the system it starts which partition it came from, and doesn't where that was
// told already: the other system's own would leave ours there, and its Linux would mount our boot
// partition for its own. So what ours told, all in memory, goes.
static void forget(void) {
  static CHAR16 *names[] = {
    L"LoaderDevicePartUUID", L"LoaderDeviceURL", L"LoaderImageIdentifier", L"LoaderFirmwareInfo", L"LoaderFirmwareType",
    L"LoaderInfo", L"LoaderFeatures", L"LoaderEntries", L"LoaderEntrySelected", L"LoaderBootCountPath", L"LoaderTimeInitUSec",
    L"LoaderTimeMenuUSec", L"LoaderTimeExecUSec", L"LoaderTpm2ActivePcrBanks",
  };
  EFI_GUID loader = {0x4a67b082, 0x0a4c, 0x41cf, {0xb6, 0xc7, 0x44, 0x0b, 0x29, 0xbb, 0x8c, 0x4f}};
  for (UINTN i = 0; i < sizeof names / sizeof *names; i++)
    uefi_call_wrapper(RT->SetVariable, 5, names[i], &loader, EFI_VARIABLE_BOOTSERVICE_ACCESS | EFI_VARIABLE_RUNTIME_ACCESS, 0, NULL);
}

EFI_STATUS efi_main(EFI_HANDLE image, EFI_SYSTEM_TABLE *table) {
  InitializeLib(image, table);
  EFI_LOADED_IMAGE *self; EFI_HANDLE next = NULL, partition;
  EFI_STATUS status = uefi_call_wrapper(BS->HandleProtocol, 3, image, &LoadedImageProtocol, (void **)&self);
  if (EFI_ERROR(status)) return status;
  CHAR16 text[37], path[256]; UINT8 uuid[16]; UINTN i = 0, p = 0, max = self->LoadOptionsSize / sizeof(CHAR16);
  const CHAR16 *options = self->LoadOptions;
  for (; i < max && i < 36 && options[i] && options[i] != L' '; i++) text[i] = options[i];
  text[i] = 0;
  while (i < max && options[i] == L' ') i++;
  for (; i < max && options[i] && options[i] != L' ' && p < 255; i++) path[p++] = options[i];
  path[p] = 0;

  if (!parse(text, uuid)) return EFI_INVALID_PARAMETER;
  partition = find(uuid);
  if (!partition) { connect_all(); partition = find(uuid); }
  status = EFI_NOT_FOUND;
  if (partition && p) {
    status = uefi_call_wrapper(BS->LoadImage, 6, FALSE, image, FileDevicePath(partition, path), NULL, 0, &next);
    if (!EFI_ERROR(status)) {
      forget();
      status = uefi_call_wrapper(BS->StartImage, 3, next, NULL, NULL);
    }
  }
  if (EFI_ERROR(status)) {
    Print(L"\nThe other system can't be started from here (%r).\nChoose it in the PC's own boot menu instead.\n", status);
    uefi_call_wrapper(BS->Stall, 1, 8000000);
  }
  return status;
}
