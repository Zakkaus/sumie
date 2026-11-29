// Test-only observer in the runner's bundle: read Notification Center without replacing delivery.
#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
#import <dispatch/dispatch.h>

#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static void snapshot(NSString *token) {
    BOOL foreground = NSApp.isActive && NSApp.keyWindow != nil;
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings) {
        const char *status = "disabled";
        if (settings.authorizationStatus == UNAuthorizationStatusNotDetermined) status = "new";
        if (settings.authorizationStatus == UNAuthorizationStatusDenied) status = "denied";
        if (settings.authorizationStatus == UNAuthorizationStatusAuthorized &&
            settings.notificationCenterSetting == UNNotificationSettingEnabled) status = "enabled";
        [center getDeliveredNotificationsWithCompletionHandler:^(NSArray<UNNotification *> *notices) {
            NSString *title = [@"title-" stringByAppendingString:token];
            NSString *body = [@"body-" stringByAppendingString:token];
            BOOL matched = NO;
            for (UNNotification *notice in notices) {
                if ([notice.request.content.title isEqualToString:title] &&
                    [notice.request.content.body isEqualToString:body]) {
                    [center removeDeliveredNotificationsWithIdentifiers:@[notice.request.identifier]];
                    matched = YES;
                    break;
                }
            }
            printf("notify snapshot %s %d %d\n", status, foreground, matched);
            fflush(stdout);
        }];
    }];
}

__attribute__((constructor)) static void install(void) {
    const char *fd = getenv("SUMIE_NOTIFY_HOOK_FD");
    if (fd == NULL) return;
    int control = atoi(fd);
    if (fcntl(control, F_SETFD, FD_CLOEXEC) == -1) abort();
    unsetenv("SUMIE_NOTIFY_HOOK_FD");
    unsetenv("DYLD_INSERT_LIBRARIES");
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        FILE *input = fdopen(control, "r");
        if (input == NULL) abort();
        char line[36]; // 32 hex digits, newline, NUL.
        while (fgets(line, sizeof line, input) != NULL) {
            @autoreleasepool {
                line[strcspn(line, "\n")] = '\0';
                NSString *token = [NSString stringWithUTF8String:line];
                dispatch_async(dispatch_get_main_queue(), ^{ snapshot(token); });
            }
        }
        fclose(input);
    });
}
