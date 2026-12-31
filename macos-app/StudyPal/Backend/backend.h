// The backend's C interface, see src/native_host.rs.
#include <stddef.h>
#include <stdint.h>
/// `kind`: 0 reply, 1 error, 2 event, 3 channel data, 4 channel bytes. Called from any
/// thread. The bytes are only valid during the call.
typedef void (*studypal_callback)(uint32_t kind, uint64_t id, const uint8_t *data, size_t len);
void studypal_start(const char *identifier, const char *version, studypal_callback callback);
void studypal_ask_permissions(void);
void studypal_invoke(uint64_t id, const char *name, const char *args);
int32_t studypal_sensors(void);
void studypal_stop(void);
