#include <CoreFoundation/CoreFoundation.h>
#include <Security/Security.h>
#include <bsm/libbsm.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#ifndef SOL_LOCAL
#define SOL_LOCAL 0
#endif
#ifndef LOCAL_PEERTOKEN
#define LOCAL_PEERTOKEN 0x006
#endif

static void write_err(char *buf, int cap, const char *msg) {
    if (!buf || cap <= 0) return;
    snprintf(buf, (size_t)cap, "%s", msg ? msg : "unknown error");
}

static CFStringRef copy_self_team_id(void) {
    SecCodeRef selfCode = NULL;
    if (SecCodeCopySelf(kSecCSDefaultFlags, &selfCode) != errSecSuccess || !selfCode) {
        return NULL;
    }
    CFDictionaryRef info = NULL;
    CFStringRef team = NULL;
    if (SecCodeCopySigningInformation(selfCode, kSecCSSigningInformation, &info) == errSecSuccess && info) {
        CFTypeRef rawTeam = CFDictionaryGetValue(info, kSecCodeInfoTeamIdentifier);
        if (rawTeam && CFGetTypeID(rawTeam) == CFStringGetTypeID()) {
            team = (CFStringRef)CFRetain(rawTeam);
        }
        CFRelease(info);
    }
    CFRelease(selfCode);
    return team;
}

/// Verifies kernel audit_token_t via LOCAL_PEERTOKEN and UID match.
/// When the daemon itself is Developer-ID signed with a Team ID and enforce_team_id != 0,
/// also verifies the peer's SecCode validity against the same Team ID.
int soteria_verify_uds_peer(int fd, int enforce_team_id, char *err_buf, int err_cap) {
    uid_t euid = (uid_t)-1;
    gid_t egid = (gid_t)-1;
    if (getpeereid(fd, &euid, &egid) != 0) {
        write_err(err_buf, err_cap, "getpeereid failed");
        return -1;
    }
    if (euid != geteuid()) {
        write_err(err_buf, err_cap, "peer UID mismatch");
        return -1;
    }

    audit_token_t token;
    memset(&token, 0, sizeof(token));
    socklen_t token_len = (socklen_t)sizeof(token);
    if (getsockopt(fd, SOL_LOCAL, LOCAL_PEERTOKEN, &token, &token_len) != 0 ||
        token_len != sizeof(token)) {
        write_err(err_buf, err_cap, "LOCAL_PEERTOKEN lookup failed");
        return -1;
    }
    if (audit_token_to_euid(token) != geteuid()) {
        write_err(err_buf, err_cap, "audit token euid mismatch");
        return -1;
    }

    if (!enforce_team_id) {
        return 0;
    }

    CFStringRef selfTeam = copy_self_team_id();
    if (!selfTeam) {
        // Unsigned/ad-hoc development binary has no Team ID; UID + LOCAL_PEERTOKEN already verified.
        return 0;
    }

    CFDataRef tokenData = CFDataCreate(kCFAllocatorDefault, (const UInt8 *)&token, sizeof(token));
    if (!tokenData) {
        CFRelease(selfTeam);
        write_err(err_buf, err_cap, "CFDataCreate failed");
        return -1;
    }
    const void *keys[] = { kSecGuestAttributeAudit };
    const void *vals[] = { tokenData };
    CFDictionaryRef attrs = CFDictionaryCreate(
        kCFAllocatorDefault,
        keys,
        vals,
        1,
        &kCFTypeDictionaryKeyCallBacks,
        &kCFTypeDictionaryValueCallBacks
    );
    CFRelease(tokenData);
    if (!attrs) {
        CFRelease(selfTeam);
        write_err(err_buf, err_cap, "CFDictionaryCreate failed");
        return -1;
    }

    SecCodeRef peerCode = NULL;
    OSStatus status = SecCodeCopyGuestWithAttributes(NULL, attrs, kSecCSDefaultFlags, &peerCode);
    CFRelease(attrs);
    if (status != errSecSuccess || !peerCode) {
        CFRelease(selfTeam);
        write_err(err_buf, err_cap, "SecCodeCopyGuestWithAttributes rejected peer");
        return -1;
    }

    CFDictionaryRef peerInfo = NULL;
    int ok = -1;
    if (SecCodeCheckValidity(peerCode, kSecCSDefaultFlags, NULL) == errSecSuccess &&
        SecCodeCopySigningInformation(peerCode, kSecCSSigningInformation, &peerInfo) == errSecSuccess &&
        peerInfo) {
        CFTypeRef peerTeam = CFDictionaryGetValue(peerInfo, kSecCodeInfoTeamIdentifier);
        if (peerTeam && CFGetTypeID(peerTeam) == CFStringGetTypeID() &&
            CFEqual(peerTeam, selfTeam)) {
            ok = 0;
        } else {
            write_err(err_buf, err_cap, "peer Team ID mismatch");
        }
        CFRelease(peerInfo);
    } else {
        write_err(err_buf, err_cap, "peer code signature invalid");
    }

    CFRelease(peerCode);
    CFRelease(selfTeam);
    return ok;
}
