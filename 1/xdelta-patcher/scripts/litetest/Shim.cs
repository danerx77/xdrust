using System;
using System.Collections.Generic;
using System.Text.Json;
namespace System.Web.Script.Serialization
{
    public class JavaScriptSerializer
    {
        public int MaxJsonLength { get; set; }
        public string Serialize(object o)
        {
            System.Text.StringBuilder sb = new System.Text.StringBuilder();
            Write(sb, o);
            return sb.ToString();
        }
        static void Write(System.Text.StringBuilder sb, object o)
        {
            if (o == null) { sb.Append("null"); return; }
            if (o is string) { sb.Append(JsonSerializer.Serialize((string)o)); return; }
            if (o is bool) { sb.Append((bool)o ? "true" : "false"); return; }
            if (o is int || o is long || o is short || o is byte) { sb.Append(Convert.ToInt64(o)); return; }
            if (o is double || o is float) { sb.Append(Convert.ToDouble(o).ToString(System.Globalization.CultureInfo.InvariantCulture)); return; }
            System.Collections.IDictionary d = o as System.Collections.IDictionary;
            if (d != null)
            {
                sb.Append('{');
                bool first = true;
                foreach (System.Collections.DictionaryEntry kv in d)
                {
                    if (!first) sb.Append(',');
                    first = false;
                    sb.Append(JsonSerializer.Serialize((string)kv.Key)).Append(':');
                    Write(sb, kv.Value);
                }
                sb.Append('}');
                return;
            }
            System.Collections.IEnumerable en = o as System.Collections.IEnumerable;
            if (en != null)
            {
                sb.Append('[');
                bool first = true;
                foreach (object x in en) { if (!first) sb.Append(','); first = false; Write(sb, x); }
                sb.Append(']');
                return;
            }
            sb.Append(JsonSerializer.Serialize(o.ToString()));
        }
        public object DeserializeObject(string json)
        {
            using (JsonDocument d = JsonDocument.Parse(json)) return Conv(d.RootElement);
        }
        static object Conv(JsonElement e)
        {
            switch (e.ValueKind)
            {
                case JsonValueKind.Object:
                    Dictionary<string, object> r = new Dictionary<string, object>();
                    foreach (JsonProperty p in e.EnumerateObject()) r[p.Name] = Conv(p.Value);
                    return r;
                case JsonValueKind.Array:
                    List<object> l = new List<object>();
                    foreach (JsonElement x in e.EnumerateArray()) l.Add(Conv(x));
                    return l.ToArray();
                case JsonValueKind.String: return e.GetString();
                case JsonValueKind.Number: { long v; if (e.TryGetInt64(out v)) return (int)Math.Min(v, int.MaxValue) == v ? (object)(int)v : (object)v; return e.GetDouble(); }
                case JsonValueKind.True: return true;
                case JsonValueKind.False: return false;
                default: return null;
            }
        }
    }
}
