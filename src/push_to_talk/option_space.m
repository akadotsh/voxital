#import <Carbon/Carbon.h>
#include <stdlib.h>

typedef void (*Transition)(void *, bool);

typedef struct {
    EventHotKeyRef key;
    EventHandlerRef handler;
    Transition transition;
    void *context;
} OptionSpace;

static OSStatus hotkey_event(EventHandlerCallRef next, EventRef event, void *data) {
    (void)next;
    EventHotKeyID id;
    OSStatus status = GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID,
                                        NULL, sizeof(id), NULL, &id);
    if (status != noErr || id.signature != 'Voxl' || id.id != 1)
        return eventNotHandledErr;
    OptionSpace *shortcut = data;
    shortcut->transition(shortcut->context, GetEventKind(event) == kEventHotKeyPressed);
    return noErr;
}

void voxital_unregister_option_space(void *handle) {
    OptionSpace *shortcut = handle;
    if (shortcut->key) UnregisterEventHotKey(shortcut->key);
    if (shortcut->handler) RemoveEventHandler(shortcut->handler);
    free(shortcut);
}

void *voxital_register_option_space(void *context, Transition transition) {
    OptionSpace *shortcut = calloc(1, sizeof(*shortcut));
    if (!shortcut) return NULL;
    shortcut->context = context;
    shortcut->transition = transition;
    EventTypeSpec events[] = {
        {kEventClassKeyboard, kEventHotKeyPressed},
        {kEventClassKeyboard, kEventHotKeyReleased}
    };
    EventTargetRef target = GetEventDispatcherTarget();
    EventHotKeyID id = {'Voxl', 1};
    if (InstallEventHandler(target, hotkey_event, 2, events, shortcut, &shortcut->handler) != noErr ||
        RegisterEventHotKey(kVK_Space, optionKey, id, target, kEventHotKeyExclusive, &shortcut->key) != noErr) {
        voxital_unregister_option_space(shortcut);
        return NULL;
    }
    return shortcut;
}

void voxital_dispatch_option_space(void) {
    EventTypeSpec events[] = {
        {kEventClassKeyboard, kEventHotKeyPressed},
        {kEventClassKeyboard, kEventHotKeyReleased}
    };
    EventRef event;
    while (ReceiveNextEvent(2, events, 0, true, &event) == noErr) {
        SendEventToEventTarget(event, GetEventDispatcherTarget());
        ReleaseEvent(event);
    }
}
