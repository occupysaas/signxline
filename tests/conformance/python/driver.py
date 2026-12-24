"""Calls one of DocuSign's Python examples, as its own page would:

  driver <scenario> <json>

The input and the output are those of ../node/driver.js. The examples read a web
session and a form, so each call is inside a request that Flask makes up for
tests. Their pages themselves aren't used: each of them asks another site for a
list of all examples first.
"""

import base64
import importlib
import json
import sys
from urllib.parse import urlsplit

sys.path.insert(0, "/source")


def example(name):
    return importlib.import_module(f"app.eSignature.examples.{name}")


def plain(result):
    """The JSON of an SDK's object, as the SDK itself would send it.

    That gives the API's own names, and leaves out what the object doesn't have.
    """
    from docusign_esign import ApiClient

    return ApiClient().sanitize_for_serialization(result)


def made(result):
    return {"envelopeId": result["envelope_id"], "url": result.get("redirect_url")}


def read(controller):
    return {"data": plain(controller.worker(controller.get_args()))}


def embedded(controller, given):
    args = controller.get_args()
    # The page would name itself.
    args["envelope_args"]["ds_return_url"] = given["returnUrl"]
    return made(controller.worker(args))


def via_email(_):
    from app.ds_config import DS_CONFIG
    from app.eSignature.views.eg002_signing_via_email import get_args

    worker = example("eg002_signing_via_email").Eg002SigningViaEmailController.worker
    return made(worker(get_args(), DS_CONFIG["doc_docx"], DS_CONFIG["doc_pdf"]))


def binary(_):
    controller = example("eg010_send_binary_docs").Eg010SendBinaryDocsController
    answer = controller.worker(controller.get_args())
    # The page's own condition.
    if not answer["status_code"] < 299:
        raise RuntimeError(f"the example got: {answer['status_code']} {json.dumps(answer['results'])}")
    return {"envelopeId": answer["results"]["envelopeId"]}


def download(_):
    controller = example("eg007_envelope_get_doc").Eg007EnvelopeGetDocController
    answer = controller.worker(controller.get_args())
    content = base64.b64encode(answer["data"]).decode("ascii")
    return {"data": {"mimetype": answer["mimetype"], "docName": answer["doc_name"], "base64": content}}


def access_code(_):
    controller = example("eg019_access_code_authentication").Eg019AccessCodeAuthenticationController
    return {"envelopeId": controller.worker(controller.get_args()).envelope_id}


def delete_or_restore(given):
    """The example has two pages: one deletes, and one restores to a folder that the person names."""
    from app.eSignature.utils import get_folder_id_by_name
    from app.eSignature.views.eg045_delete_restore_envelope import delete_folder_id

    controller = example("eg045_delete_restore_envelope").Eg045DeleteRestoreEnvelopeController
    args = {
        "account_id": given["account"],
        "base_path": given["basePath"],
        "access_token": given["token"],
        "envelope_id": given["envelopeId"],
    }
    name = given.get("folderName")
    if not name:
        return {"data": plain(controller.delete_envelope({**args, "delete_folder_id": delete_folder_id}))}
    args["from_folder_id"] = delete_folder_id
    folder_id = get_folder_id_by_name(controller.get_folders(args).folders, name)
    if folder_id is None:
        raise RuntimeError(f"the example finds no folder {name}")
    return {"data": plain(controller.move_envelope_to_folder({**args, "folder_id": folder_id}))}


SCENARIOS = {
    "1": lambda given: embedded(example("eg001_embedded_signing").Eg001EmbeddedSigningController, given),
    "2": via_email,
    "3": binary,
    "4": lambda _: read(example("eg003_list_envelopes").Eg003ListEnvelopesController),
    "5": lambda _: read(example("eg004_envelope_info").Eg004EnvelopeInfoController),
    "6": lambda _: read(example("eg005_envelope_recipients").Eg005EnvelopeRecipientsController),
    "7": lambda _: read(example("eg006_envelope_docs").Eg006EnvelopeDocsController),
    "8": download,
    # The example spells it like this.
    "9": lambda _: read(example("eg015_envelope_tab_data").Eg015EnvelopeTabDateController),
    "10": lambda given: embedded(example("eg016_set_tab_values").Eg016SetTabValuesController, given),
    "11": access_code,
    "12": lambda _: read(example("eg018_envelope_custom_field_data").Eg018EnvelopeCustomFieldDataController),
    "13": delete_or_restore,
}


def fill(session, given):
    """What the pages before have kept."""
    session["ds_account_id"] = given["account"]
    session["ds_base_path"] = given["basePath"]
    session["ds_access_token"] = given["token"]
    if "envelopeId" in given:
        session["envelope_id"] = given["envelopeId"]
    if "documents" in given:
        documents = [
            {"document_id": item["documentId"], "name": item["name"], "type": item["type"]}
            for item in given["documents"]
        ]
        session["envelope_documents"] = {"envelope_id": given["envelopeId"], "documents": documents}


def main(scenario, text):
    if scenario not in SCENARIOS:
        raise RuntimeError(f"no driver for scenario {scenario}")
    given = json.loads(text)
    form = {
        "signer_email": given["signer"]["email"],
        "signer_name": given["signer"]["name"],
        "cc_email": given["copy"]["email"],
        "cc_name": given["copy"]["name"],
        "accessCode": given.get("accessCode"),
        "document_id": given.get("documentId"),
    }
    from app import app
    from flask import session

    site = urlsplit(given["returnUrl"])
    form = {name: value for name, value in form.items() if value is not None}
    with app.test_request_context(base_url=f"{site.scheme}://{site.netloc}", method="POST", data=form):
        fill(session, given)
        answer = {"envelopeId": given.get("envelopeId"), **SCENARIOS[scenario](given)}
    return {name: value for name, value in answer.items() if value is not None}


def tell(error):
    if not hasattr(error, "body"):
        return str(error) if type(error) is RuntimeError else f"{type(error).__name__}: {error}"
    # The SDK's, whose own text has all the headers of the answer.
    body = error.body.decode("utf-8", "replace") if isinstance(error.body, bytes) else error.body
    return f"{error.reason}: {error.status} {body}"


if __name__ == "__main__":
    try:
        said = main(*sys.argv[1:])
    except Exception as error:
        print(json.dumps({"error": tell(error)}))
        sys.exit(1)
    print(json.dumps(said))
