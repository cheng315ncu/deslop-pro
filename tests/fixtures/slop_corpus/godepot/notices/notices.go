package notices

import (
	"fmt"

	"example.com/slop-corpus/godepot/common"
	"example.com/slop-corpus/godepot/geometry"
)

func PickupNotice(parcels, x, y int) string {
	distance := geometry.Manhattan(geometry.Origin(), geometry.At(x, y))
	return fmt.Sprintf("%s ready, %d blocks away", common.Plural(parcels, "parcel"), distance)
}
