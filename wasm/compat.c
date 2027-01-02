/* SPDX-License-Identifier: Apache-2.0 */
#include "postgres.h"
#include "catalog/objectaccess.h"
#include "catalog/pg_proc.h"

#include <errno.h>
#include <stdint.h>
#include <stdlib.h>

/* Rust's System allocator uses posix_memalign for over-aligned objects.
 * PGlite exports aligned_alloc, which also needs a multiple of alignment. */
int
posix_memalign(void **out, size_t alignment, size_t size)
{
	void *ptr;

	if (alignment < sizeof(void *) || (alignment & (alignment - 1)))
		return EINVAL;
	if (size > SIZE_MAX - (alignment - 1))
		return ENOMEM;
	ptr = aligned_alloc(alignment, (size + alignment - 1) & ~(alignment - 1));
	if (!ptr)
		return ENOMEM;
	*out = ptr;
	return 0;
}

/* The loader exposes the hook variable but omits the dispatch function. */
void
RunFunctionExecuteHook(Oid objectId)
{
	object_access_hook(OAT_FUNCTION_EXECUTE, ProcedureRelationId, objectId, 0, NULL);
}
