// The props of an object, as they come from the programs. Those without a value are `true`.
type Prop = string | true | undefined;
interface Props {
    [name: string]: Prop;
}

function flag(value: Prop) {
    return value !== undefined && value !== "false" && value !== "0";
}
/** The text of a prop, which is empty if there is none */
function words(value: Prop) {
    return typeof value === "string" ? value : "";
}
